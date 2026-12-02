//! `bytejenga` command line interface.

mod io;

use bytejenga_core::engine::{Engine, SearchConfig, StepResult, StopReason};
use bytejenga_core::hash::sha256_tagged;
use bytejenga_core::report::{build_report, parse_report, share_card, Report, ReportInput};
use bytejenga_core::{Candidate, Mode, Oracle, Preset, Status};
use bytejenga_png::{fixtures, prepare, BaselineError, Contract, Limits};
use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// Stable exit codes.
mod exit {
    pub const OK: i32 = 0;
    pub const USAGE: i32 = 2;
    pub const BUDGET_STOP: i32 = 10;
    pub const CANCELLED: i32 = 11;
    pub const BASELINE_UNSUPPORTED: i32 = 20;
    pub const RESOURCE_LIMIT: i32 = 21;
    pub const VERIFICATION_FAILED: i32 = 30;
    pub const IO_REFUSED: i32 = 40;
    pub const INTERNAL: i32 = 70;
}

#[derive(Parser)]
#[command(
    name = "bytejenga",
    version,
    about = "Pull the bytes. Keep the file standing.",
    long_about = "ByteJenga removes parts of a file while a preservation contract (e.g. identical decoded pixels) keeps passing.\n\nExit codes: 0 verified result (search completed), 10 verified result but search stopped by budget/time, 11 cancelled (best verified result written), 20 input invalid/unsupported, 21 input rejected by resource limits, 30 verification failed, 40 output refused / I/O error, 70 internal error."
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show the chunk structure and baseline status of a PNG.
    Inspect {
        file: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Search for a smaller file that still satisfies a contract.
    Minimize {
        input: PathBuf,
        /// png-rgba-exact | png-rgba-exact-color | png-decodable
        #[arg(long, default_value = "png-rgba-exact")]
        preserve: String,
        /// structural (Mode B, default) | pure (Mode A)
        #[arg(long, default_value = "structural")]
        mode: String,
        /// quick | balanced | exhaustive
        #[arg(long, default_value = "balanced")]
        preset: String,
        #[arg(long)]
        max_attempts: Option<u64>,
        /// Wall-clock limit; makes the explored prefix timing-dependent.
        #[arg(long)]
        max_time_ms: Option<u64>,
        #[arg(long)]
        output: PathBuf,
        /// Write the experiment report / replay manifest (.jenga.json).
        #[arg(long)]
        report: Option<PathBuf>,
        /// Include the input file name in the report (omitted by default).
        #[arg(long)]
        include_name: bool,
        #[arg(long)]
        json: bool,
        #[arg(long, short)]
        quiet: bool,
    },
    /// Independently check a candidate against an original under a contract.
    Verify {
        #[arg(long)]
        original: PathBuf,
        #[arg(long)]
        candidate: PathBuf,
        #[arg(long, default_value = "png-rgba-exact")]
        contract: String,
        #[arg(long)]
        json: bool,
    },
    /// Re-run a manifest's accepted moves against the original, re-judging each.
    Replay {
        #[arg(long)]
        original: PathBuf,
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Write the transparent fixtures and a real demo run into a new directory.
    Demo {
        #[arg(long, default_value = "./bytejenga-demo")]
        output_dir: PathBuf,
    },
    /// Check a challenge submission: original, candidate and manifest.
    VerifyChallenge {
        #[arg(long)]
        challenge: PathBuf,
        #[arg(long)]
        original: PathBuf,
        #[arg(long)]
        candidate: PathBuf,
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Print a privacy-preserving share card for a report.
    Card {
        #[arg(long)]
        manifest: PathBuf,
        /// Include file hashes (they can identify known files).
        #[arg(long)]
        include_hashes: bool,
    },
}

struct Fail(i32, String);

impl From<io::IoFail> for Fail {
    fn from(e: io::IoFail) -> Self {
        Fail(exit::IO_REFUSED, e.0)
    }
}

fn baseline_fail(e: BaselineError) -> Fail {
    let code = match e {
        BaselineError::Limit { .. } => exit::RESOURCE_LIMIT,
        _ => exit::BASELINE_UNSUPPORTED,
    };
    Fail(code, e.to_string())
}

fn parse_contract(s: &str) -> Result<Contract, Fail> {
    Contract::parse(s).ok_or_else(|| {
        Fail(
            exit::USAGE,
            format!(
                "unknown contract {:?}; use png-rgba-exact, png-rgba-exact-color or png-decodable",
                s
            ),
        )
    })
}

fn main() {
    // Behave like a normal Unix tool when piped into `head`.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let cli = Cli::parse();
    let code = match std::panic::catch_unwind(|| dispatch(cli)) {
        Ok(Ok(code)) => code,
        Ok(Err(Fail(code, msg))) => {
            eprintln!("bytejenga: error: {}", clean(&msg));
            code
        }
        Err(_) => {
            eprintln!("bytejenga: internal error");
            exit::INTERNAL
        }
    };
    std::process::exit(code);
}

fn dispatch(cli: Cli) -> Result<i32, Fail> {
    match cli.cmd {
        Cmd::Inspect { file, json } => cmd_inspect(&file, json),
        Cmd::Minimize {
            input,
            preserve,
            mode,
            preset,
            max_attempts,
            max_time_ms,
            output,
            report,
            include_name,
            json,
            quiet,
        } => {
            let contract = parse_contract(&preserve)?;
            let mode = Mode::parse(&mode)
                .ok_or_else(|| Fail(exit::USAGE, "mode must be pure or structural".into()))?;
            let preset = Preset::parse(&preset).ok_or_else(|| {
                Fail(
                    exit::USAGE,
                    "preset must be quick, balanced or exhaustive".into(),
                )
            })?;
            cmd_minimize(MinimizeArgs {
                input,
                contract,
                mode,
                preset,
                max_attempts,
                max_time_ms,
                output,
                report,
                include_name,
                json,
                quiet,
            })
        }
        Cmd::Verify {
            original,
            candidate,
            contract,
            json,
        } => cmd_verify(&original, &candidate, parse_contract(&contract)?, json),
        Cmd::Replay {
            original,
            manifest,
            output,
            json,
        } => cmd_replay(&original, &manifest, &output, json),
        Cmd::Demo { output_dir } => cmd_demo(&output_dir),
        Cmd::VerifyChallenge {
            challenge,
            original,
            candidate,
            manifest,
            json,
        } => cmd_verify_challenge(&challenge, &original, &candidate, &manifest, json),
        Cmd::Card {
            manifest,
            include_hashes,
        } => {
            let text = io::read_text(&manifest, 64 << 20)?;
            let r = parse_report(&text).map_err(|e| Fail(exit::VERIFICATION_FAILED, e))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&share_card(&r, include_hashes)).unwrap()
            );
            Ok(exit::OK)
        }
    }
}

fn cmd_inspect(file: &Path, json: bool) -> Result<i32, Fail> {
    let limits = Limits::default();
    let bytes = io::read_input(file, limits.max_input_bytes)?;
    let ins = bytejenga_png::inspect(&bytes, &limits);
    if json {
        println!("{}", serde_json::to_string_pretty(&ins).unwrap());
    } else {
        println!("BYTEJENGA / INSPECT");
        println!("Size            {} bytes", group(ins.size));
        println!("SHA-256         {}", ins.sha256);
        if let (Some(w), Some(h)) = (&ins.width, &ins.height) {
            println!(
                "Image           {}x{}, {}-bit {}{}",
                w,
                h,
                ins.bit_depth.unwrap_or(0),
                ins.color_type.clone().unwrap_or_default(),
                if ins.interlaced == Some(true) {
                    ", interlaced"
                } else {
                    ""
                }
            )
        }
        println!(
            "Strict          {}",
            match &ins.strict_valid {
                Ok(_) => "valid".to_string(),
                Err(e) => format!("INVALID: {}", e),
            }
        );
        println!(
            "Baseline        {}",
            match &ins.baseline {
                Ok(s) => s.clone(),
                Err(e) => e.clone(),
            }
        );
        println!();
        println!(
            "{:>4}  {:>10}  {:>9}  {:<4}  {:<3}  label",
            "#", "offset", "length", "type", "crc"
        );
        for c in &ins.chunks {
            println!(
                "{:>4}  {:>10}  {:>9}  {:<4}  {:<3}  {}",
                c.index,
                c.offset,
                c.length,
                c.ctype,
                if c.crc_ok { "ok" } else { "BAD" },
                c.label
            );
        }
        if ins.trailing_bytes > 0 {
            println!("      + {} trailing bytes after IEND", ins.trailing_bytes);
        }
        if let Some(e) = &ins.scan_error {
            println!("scan stopped: {}", e);
        }
    }
    Ok(if ins.baseline.is_ok() {
        exit::OK
    } else {
        exit::BASELINE_UNSUPPORTED
    })
}

struct MinimizeArgs {
    input: PathBuf,
    contract: Contract,
    mode: Mode,
    preset: Preset,
    max_attempts: Option<u64>,
    max_time_ms: Option<u64>,
    output: PathBuf,
    report: Option<PathBuf>,
    include_name: bool,
    json: bool,
    quiet: bool,
}

fn now_ms_clock() -> Box<dyn Fn() -> f64> {
    let t0 = Instant::now();
    Box::new(move || t0.elapsed().as_secs_f64() * 1000.0)
}

/// Run a full minimization in memory; returns (engine, report).
fn minimize_bytes(
    bytes: &[u8],
    contract: Contract,
    mode: Mode,
    config: SearchConfig,
    input_name: Option<String>,
    cancel: Option<Arc<AtomicBool>>,
    mut progress: impl FnMut(&Engine),
) -> Result<(Engine, Report), Fail> {
    let p = prepare(bytes, contract, mode, Limits::default()).map_err(baseline_fail)?;
    let orig: Rc<[u8]> = bytes.to_vec().into();
    let mut e = Engine::new(
        orig,
        p.oracle.clone(),
        p.transformer.clone(),
        config,
        Candidate::original(bytes.len() as u64),
        now_ms_clock(),
    );
    loop {
        if cancel
            .as_ref()
            .map(|c| c.load(Ordering::SeqCst))
            .unwrap_or(false)
        {
            e.cancel();
        }
        match e.step() {
            StepResult::Done => break,
            StepResult::Attempt(_) => progress(&e),
        }
    }
    let report = build_report(ReportInput {
        original: bytes,
        input_name,
        oracle: p.oracle.as_ref(),
        contract_description: contract.description().into(),
        transformer: p.transformer.as_ref(),
        config: e.config().clone(),
        stop_reason: e.stop_reason(),
        passes_run: e.passes_run(),
        elapsed_ms: e.elapsed_ms(),
        counters: e.counters().clone(),
        claims: e.claims().clone(),
        moves: e.accepted_moves().to_vec(),
        final_candidate: e.best().clone(),
        limitations: bytejenga_png::limitations(contract),
    });
    Ok((e, report))
}

fn cmd_minimize(a: MinimizeArgs) -> Result<i32, Fail> {
    let limits = Limits::default();
    let bytes = io::read_input(&a.input, limits.max_input_bytes)?;
    let input_hash = sha256_tagged(&bytes);
    // Refuse unsafe destinations before doing any work.
    io::check_destination(&a.output, &a.input)?;
    if let Some(r) = &a.report {
        io::check_destination(r, &a.input)?;
        if io::same_target(r, &a.output) {
            return Err(Fail(
                exit::IO_REFUSED,
                "report and output paths are the same".into(),
            ));
        }
    }
    let mut config = SearchConfig::preset(a.preset, a.mode);
    if let Some(m) = a.max_attempts {
        config.max_attempts = m;
    }
    config.max_wall_ms = a.max_time_ms.map(|m| m as f64);

    let cancel = Arc::new(AtomicBool::new(false));
    {
        let c = cancel.clone();
        let _ = ctrlc::set_handler(move || c.store(true, Ordering::SeqCst));
    }
    let show = !a.quiet && !a.json;
    let mut last_print = 0u64;
    let name = a
        .include_name
        .then(|| {
            a.input
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .flatten();
    let (engine, report) = minimize_bytes(
        &bytes,
        a.contract,
        a.mode,
        config,
        name,
        Some(cancel),
        |e| {
            if show && (e.counters().attempts - last_print >= 25 || e.counters().attempts == 1) {
                last_print = e.counters().attempts;
                eprint!(
                    "\r  attempts {:>6}  accepted {:>4}  rejected {:>5}  size {:>10}",
                    e.counters().attempts,
                    e.counters().accepted,
                    e.counters().rejected,
                    group(e.best().len())
                );
            }
        },
    )?;
    if show {
        eprintln!();
    }

    if !report.verification.verified {
        return Err(Fail(
            exit::VERIFICATION_FAILED,
            format!(
                "final verification failed; nothing written: {:?}",
                report.verification
            ),
        ));
    }
    io::write_new(&a.output, &a.input, engine.best_bytes())?;
    if let Some(r) = &a.report {
        io::write_new(
            r,
            &a.input,
            serde_json::to_string_pretty(&report).unwrap().as_bytes(),
        )?;
    }
    // Input must be unchanged.
    let after = io::read_input(&a.input, limits.max_input_bytes)?;
    if sha256_tagged(&after) != input_hash {
        return Err(Fail(
            exit::INTERNAL,
            "input file changed during the run".into(),
        ));
    }

    if a.json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    } else if !a.quiet {
        print_summary(&a.input, &report, a.contract);
        println!("Output          {}", a.output.display());
        if let Some(r) = &a.report {
            println!("Report          {}", r.display());
        }
    }
    Ok(match report.search.stop_reason {
        Some(StopReason::Completed) | None => exit::OK,
        Some(StopReason::Cancelled) => exit::CANCELLED,
        Some(_) => exit::BUDGET_STOP,
    })
}

/// Make untrusted text (from manifests/challenges) safe to print: drop
/// control characters (including ESC) and cap the length.
fn clean(s: &str) -> String {
    let mut out: String = s.chars().filter(|c| !c.is_control()).take(1000).collect();
    if s.chars().count() > 1000 {
        out.push('…');
    }
    out
}

fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn print_summary(input: &Path, r: &Report, contract: Contract) {
    println!();
    println!("BYTEJENGA / THE FILE SURVIVAL LAB");
    println!(
        "Input                 {}",
        input
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    );
    println!("Original              {} bytes", group(r.input.size));
    println!("Current candidate     {} bytes", group(r.result.size));
    println!(
        "Removed original      {} bytes",
        group(r.result.removed_original_bytes)
    );
    if r.result.generated_bytes > 0 {
        println!(
            "Generated (repairs)   {} bytes",
            group(r.result.generated_bytes)
        );
    }
    println!("Net savings           {:.1}%", r.result.net_savings_percent);
    println!(
        "Preservation          {} — {}",
        r.contract.id,
        contract.title()
    );
    println!("Decoder               {}", r.contract.decoder_id);
    println!(
        "Search mode           {}",
        match r.mode {
            Mode::Pure => "Mode A: pure removal (subsequence of original)",
            Mode::Structural => "Mode B: structural deletion with repair",
        }
    );
    println!(
        "Attempts              {} (accepted {}, rejected {}, indeterminate {}, cache hits {})",
        r.counters.attempts,
        r.counters.accepted,
        r.counters.rejected,
        r.counters.indeterminate,
        r.counters.cache_hits
    );
    let stop = match r.search.stop_reason {
        Some(StopReason::Completed) => "search completed",
        Some(StopReason::AttemptBudget) => "search incomplete (attempt budget reached)",
        Some(StopReason::WallTime) => "search incomplete (time limit reached)",
        Some(StopReason::Cancelled) => "search cancelled",
        None => "unknown",
    };
    println!(
        "Status                {}; {}",
        if r.verification.verified {
            "candidate verified"
        } else {
            "NOT VERIFIED"
        },
        stop
    );
    if r.claims.single_unit_irreducible {
        println!("Claim                 every single eligible unit was tested against the final candidate and rejected");
    }
    if r.claims.single_byte_irreducible {
        println!("Claim                 every single-byte deletion was tested against the final candidate and rejected");
    }
    println!("Elapsed               {:.0} ms", r.search.elapsed_ms);
}

#[derive(Serialize)]
struct VerifyOut {
    contract: String,
    status: Status,
    stage: String,
    reason: String,
    original_size: u64,
    candidate_size: u64,
    pure_subsequence: bool,
}

fn cmd_verify(
    original: &Path,
    candidate: &Path,
    contract: Contract,
    json: bool,
) -> Result<i32, Fail> {
    let limits = Limits::default();
    let o = io::read_input(original, limits.max_input_bytes)?;
    let c = io::read_input(candidate, limits.max_input_bytes)?;
    let oracle = bytejenga_png::PngOracle::prepare(&o, contract, limits).map_err(baseline_fail)?;
    let v = oracle.evaluate(&c);
    let out = VerifyOut {
        contract: contract.id().into(),
        status: v.status,
        stage: v.stage,
        reason: v.reason,
        original_size: o.len() as u64,
        candidate_size: c.len() as u64,
        pure_subsequence: bytejenga_core::candidate::is_byte_subsequence(&o, &c),
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&out).unwrap());
    } else {
        println!(
            "{}: {} ({} stage: {})",
            out.contract,
            match out.status {
                Status::Pass => "PASS",
                Status::Fail => "FAIL",
                Status::Indeterminate => "INDETERMINATE",
            },
            out.stage,
            out.reason
        );
        println!(
            "{} -> {} bytes; byte subsequence of original: {}",
            out.original_size, out.candidate_size, out.pure_subsequence
        );
    }
    Ok(if out.status == Status::Pass {
        exit::OK
    } else {
        exit::VERIFICATION_FAILED
    })
}

/// Replay a manifest against an original. Returns final bytes.
fn replay_manifest(o: &[u8], r: &Report) -> Result<Vec<u8>, Fail> {
    if sha256_tagged(o) != r.input.sha256 || o.len() as u64 != r.input.size {
        return Err(Fail(
            exit::VERIFICATION_FAILED,
            "original does not match the manifest's input hash".into(),
        ));
    }
    let contract = Contract::parse(&r.contract.id).ok_or_else(|| {
        Fail(
            exit::VERIFICATION_FAILED,
            format!("unknown contract {}", clean(&r.contract.id)),
        )
    })?;
    let p = prepare(o, contract, r.mode, Limits::default()).map_err(baseline_fail)?;
    let start = Candidate::original(o.len() as u64);
    let c = bytejenga_core::engine::replay_moves(
        o,
        p.oracle.as_ref(),
        p.transformer.as_ref(),
        &start,
        &r.accepted_moves,
    )
    .map_err(|e| Fail(exit::VERIFICATION_FAILED, format!("replay failed: {}", e)))?;
    let bytes = c.materialize(o);
    if sha256_tagged(&bytes) != r.result.sha256 {
        return Err(Fail(
            exit::VERIFICATION_FAILED,
            "replayed result hash differs from manifest".into(),
        ));
    }
    if !p.oracle.evaluate(&bytes).is_pass() {
        return Err(Fail(
            exit::VERIFICATION_FAILED,
            "replayed result fails the contract".into(),
        ));
    }
    if r.mode == Mode::Pure && !bytejenga_core::candidate::is_byte_subsequence(o, &bytes) {
        return Err(Fail(
            exit::VERIFICATION_FAILED,
            "pure-mode result is not a subsequence".into(),
        ));
    }
    Ok(bytes)
}

fn cmd_replay(original: &Path, manifest: &Path, output: &Path, json: bool) -> Result<i32, Fail> {
    let o = io::read_input(original, Limits::default().max_input_bytes)?;
    io::check_destination(output, original)?;
    let text = io::read_text(manifest, 64 << 20)?;
    let r = parse_report(&text).map_err(|e| Fail(exit::VERIFICATION_FAILED, e))?;
    let bytes = replay_manifest(&o, &r)?;
    io::write_new(output, original, &bytes)?;
    if json {
        println!(
            "{}",
            serde_json::json!({"replayed": true, "moves": r.accepted_moves.len(), "sha256": sha256_tagged(&bytes), "size": bytes.len()})
        );
    } else {
        println!(
            "Replayed {} accepted moves; every step re-judged by {}.",
            r.accepted_moves.len(),
            clean(&r.contract.id)
        );
        println!("Result {} bytes, {}", bytes.len(), sha256_tagged(&bytes));
        println!("Output {}", output.display());
    }
    Ok(exit::OK)
}

fn cmd_demo(dir: &Path) -> Result<i32, Fail> {
    if dir.exists() {
        return Err(Fail(
            exit::IO_REFUSED,
            format!("{} already exists; choose a new directory", dir.display()),
        ));
    }
    std::fs::create_dir_all(dir).map_err(|e| Fail(exit::IO_REFUSED, e.to_string()))?;
    let mut readme = String::from("ByteJenga demo fixtures (generated by `bytejenga demo`; project-owned, procedurally generated).\n\n");
    for f in fixtures::all() {
        let p = dir.join(f.file_name);
        io::write_new(&p, Path::new("/nonexistent-input"), &f.bytes)?;
        readme.push_str(&format!(
            "{}  {} bytes  {}\n  {}\n\n",
            f.file_name,
            f.bytes.len(),
            sha256_tagged(&f.bytes),
            f.description
        ));
    }
    io::write_new(
        &dir.join("FIXTURES.txt"),
        Path::new("/nonexistent-input"),
        readme.as_bytes(),
    )?;
    let f = fixtures::metadata_heavy();
    let (e, report) = minimize_bytes(
        &f.bytes,
        Contract::RgbaExact,
        Mode::Structural,
        SearchConfig::preset(Preset::Balanced, Mode::Structural),
        Some(f.file_name.into()),
        None,
        |_| {},
    )?;
    if !report.verification.verified {
        return Err(Fail(
            exit::VERIFICATION_FAILED,
            "demo result failed verification".into(),
        ));
    }
    let input = dir.join(f.file_name);
    io::write_new(&dir.join("jenga-tower.jenga.png"), &input, e.best_bytes())?;
    io::write_new(
        &dir.join("jenga-tower.jenga.json"),
        &input,
        serde_json::to_string_pretty(&report).unwrap().as_bytes(),
    )?;
    println!("Wrote fixtures to {}", dir.display());
    print_summary(&input, &report, Contract::RgbaExact);
    println!(
        "NOTE: {} is a constructed challenge with deliberately added metadata.",
        f.file_name
    );
    Ok(exit::OK)
}

/// Challenge definition (`challenges/*.challenge.json`).
#[derive(Deserialize, Serialize)]
struct Challenge {
    schema: String,
    id: String,
    title: String,
    original_file: String,
    original_sha256: String,
    contract: String,
    mode: Mode,
    /// e.g. "unlimited" or "attempts<=2000"
    budget_category: String,
    max_attempts: Option<u64>,
    objective: String,
    tie_breaking: String,
}

fn cmd_verify_challenge(
    ch: &Path,
    original: &Path,
    candidate: &Path,
    manifest: &Path,
    json: bool,
) -> Result<i32, Fail> {
    let c: Challenge = serde_json::from_str(&io::read_text(ch, 1 << 20)?)
        .map_err(|e| Fail(exit::USAGE, format!("invalid challenge: {}", e)))?;
    if c.schema != "bytejenga-challenge-v1" {
        return Err(Fail(exit::USAGE, "unsupported challenge schema".into()));
    }
    let o = io::read_input(original, Limits::default().max_input_bytes)?;
    let cand = io::read_input(candidate, Limits::default().max_input_bytes)?;
    let r = parse_report(&io::read_text(manifest, 64 << 20)?)
        .map_err(|e| Fail(exit::VERIFICATION_FAILED, e))?;
    let mut problems = Vec::new();
    if sha256_tagged(&o) != c.original_sha256 {
        problems.push("original does not match the challenge hash".to_string());
    }
    let contract = parse_contract(&c.contract)?;
    if Contract::parse(&r.contract.id) != Some(contract) {
        problems.push(format!(
            "manifest contract {} is not the challenge contract {}",
            clean(&r.contract.id),
            contract.id()
        ));
    }
    if r.mode != c.mode {
        problems.push("manifest mode differs from the challenge mode".into());
    }
    // Attempt counts in a manifest are self-reported. For budgeted
    // categories, re-run the deterministic search with the recorded config
    // and require it to reproduce the same result within the budget.
    let mut budget_note = "unlimited budget category".to_string();
    if let Some(m) = c.max_attempts {
        let cfg = &r.search.config;
        if cfg.max_attempts > m {
            problems.push(format!("budget category requires max_attempts <= {}", m));
        } else if cfg.max_wall_ms.is_some() {
            problems.push(
                "budgeted categories require runs without a wall-time limit (not reproducible)"
                    .into(),
            );
        } else if problems.is_empty() {
            match minimize_bytes(&o, contract, c.mode, cfg.clone(), None, None, |_| {}) {
                Ok((e, _)) if e.best_hash() == r.result.sha256 && e.counters().attempts <= m => {
                    budget_note = format!("budget verified by deterministic re-run ({} attempts)", e.counters().attempts);
                }
                Ok(_) => problems.push("a deterministic re-run with the recorded config did not reproduce this result within the budget".into()),
                Err(Fail(_, e)) => problems.push(e),
            }
        }
    }
    if sha256_tagged(&cand) != r.result.sha256 {
        problems.push("candidate does not match the manifest result hash".into());
    }
    if problems.is_empty() {
        if let Err(Fail(_, e)) = replay_manifest(&o, &r) {
            problems.push(e);
        }
    }
    let verified = problems.is_empty();
    if json {
        println!(
            "{}",
            serde_json::json!({"challenge": c.id, "verified": verified, "score_bytes": cand.len(), "budget": budget_note, "problems": problems})
        );
    } else {
        println!("Challenge {} — {}", clean(&c.id), clean(&c.title));
        if verified {
            println!(
                "VERIFIED: {} bytes (objective: {}; ties: {}; {})",
                cand.len(),
                clean(&c.objective),
                clean(&c.tie_breaking),
                budget_note
            );
        } else {
            println!("NOT VERIFIED:");
            for p in &problems {
                println!("  - {}", clean(p));
            }
        }
    }
    Ok(if verified {
        exit::OK
    } else {
        exit::VERIFICATION_FAILED
    })
}
