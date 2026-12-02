//! End-to-end tests of the PNG adapter driven by the core engine.

use bytejenga_core::engine::{Engine, SearchConfig, StopReason};
use bytejenga_core::report::{build_report, ReportInput};
use bytejenga_core::{Candidate, Mode, Oracle, Preset, Status};
use bytejenga_png::{fixtures, prepare, BaselineError, Contract, Limits, PngOracle};
use std::rc::Rc;

fn run(
    bytes: &[u8],
    contract: Contract,
    mode: Mode,
    preset: Preset,
) -> (Engine, bytejenga_png::Prepared) {
    let p = prepare(bytes, contract, mode, Limits::default()).expect("baseline");
    let orig: Rc<[u8]> = bytes.to_vec().into();
    let mut e = Engine::new(
        orig,
        p.oracle.clone(),
        p.transformer.clone(),
        SearchConfig::preset(preset, mode),
        Candidate::original(bytes.len() as u64),
        Box::new(|| 0.0),
    );
    e.run(|_| false);
    (e, p)
}

fn report(
    bytes: &[u8],
    e: &Engine,
    p: &bytejenga_png::Prepared,
    contract: Contract,
) -> bytejenga_core::report::Report {
    build_report(ReportInput {
        original: bytes,
        input_name: None,
        oracle: p.oracle.as_ref(),
        contract_description: contract.description().into(),
        transformer: p.transformer.as_ref(),
        config: e.config().clone(),
        stop_reason: e.stop_reason(),
        passes_run: e.passes_run(),
        elapsed_ms: 0.0,
        counters: e.counters().clone(),
        claims: e.claims().clone(),
        moves: e.accepted_moves().to_vec(),
        final_candidate: e.best().clone(),
        limitations: vec![],
    })
}

#[test]
fn metadata_heavy_shrinks_with_identical_raster_structural() {
    let f = fixtures::metadata_heavy();
    let (e, p) = run(
        &f.bytes,
        Contract::RgbaExact,
        Mode::Structural,
        Preset::Balanced,
    );
    assert_eq!(e.stop_reason(), Some(StopReason::Completed));
    assert!(
        e.best().len() < f.bytes.len() as u64 / 2,
        "{} vs {}",
        e.best().len(),
        f.bytes.len()
    );
    // Independent check with a fresh oracle.
    let fresh = PngOracle::prepare(&f.bytes, Contract::RgbaExact, Limits::default()).unwrap();
    assert!(fresh.evaluate(e.best_bytes()).is_pass());
    assert_eq!(
        fresh.decode_for_preview(e.best_bytes()).unwrap().rgba,
        fresh.baseline().rgba
    );
    let r = report(&f.bytes, &e, &p, Contract::RgbaExact);
    assert!(r.verification.verified, "{:?}", r.verification);
    // IDATs were merged -> generated repair bytes, not pure.
    assert!(r.result.generated_bytes > 0);
    assert!(!r.result.pure_subsequence);
    assert!(e.claims().single_unit_irreducible);
    // Search saw rejections (IDAT/IHDR-dependent removals).
    assert!(e.counters().rejected > 0);
}

#[test]
fn metadata_heavy_pure_mode_is_subsequence() {
    let f = fixtures::metadata_heavy();
    let (e, p) = run(&f.bytes, Contract::RgbaExact, Mode::Pure, Preset::Quick);
    assert!(e.best().len() < f.bytes.len() as u64 / 2);
    assert!(e.best().is_pure_subsequence());
    assert!(bytejenga_core::candidate::is_byte_subsequence(
        &f.bytes,
        e.best_bytes()
    ));
    let r = report(&f.bytes, &e, &p, Contract::RgbaExact);
    assert!(r.verification.verified);
    assert_eq!(r.verification.subsequence_verified, Some(true));
    assert_eq!(r.result.generated_bytes, 0);
}

#[test]
fn required_removal_rejected_and_state_intact() {
    let f = fixtures::metadata_heavy();
    let p = prepare(
        &f.bytes,
        Contract::RgbaExact,
        Mode::Structural,
        Limits::default(),
    )
    .unwrap();
    let cand = Candidate::original(f.bytes.len() as u64);
    let idat = p
        .regions
        .iter()
        .find(|r| r.label.starts_with("IDAT"))
        .unwrap();
    let u = p.transformer.unit_for_region(&cand, &idat.id).unwrap();
    let a = p.transformer.apply(&f.bytes, &cand, &[u.spec]).unwrap();
    let v = p.oracle.evaluate(&a.candidate.materialize(&f.bytes));
    assert_ne!(v.status, Status::Pass);
    // original candidate still verifies
    assert!(p.oracle.evaluate(&cand.materialize(&f.bytes)).is_pass());
}

#[test]
fn ordinary_png_honest_no_improvement() {
    let f = fixtures::ordinary();
    let (e, _) = run(
        &f.bytes,
        Contract::RgbaExact,
        Mode::Structural,
        Preset::Balanced,
    );
    assert_eq!(e.best().len(), f.bytes.len() as u64);
    assert_eq!(e.counters().accepted, 0);
}

#[test]
fn palette_trns_is_required() {
    let f = fixtures::palette();
    let (e, _) = run(
        &f.bytes,
        Contract::RgbaExact,
        Mode::Structural,
        Preset::Balanced,
    );
    let out = bytejenga_png::chunks::scan(e.best_bytes(), 100);
    let names: Vec<String> = out.chunks.iter().map(|c| c.name()).collect();
    assert!(names.contains(&"tRNS".to_string()), "{:?}", names);
    assert!(names.contains(&"PLTE".to_string()));
    assert!(!names.contains(&"hIST".to_string()));
    assert!(!names.contains(&"tEXt".to_string()));
}

#[test]
fn color_contract_protects_metadata() {
    let f = fixtures::gamma();
    let (e1, _) = run(
        &f.bytes,
        Contract::RgbaExact,
        Mode::Structural,
        Preset::Quick,
    );
    let (e2, _) = run(
        &f.bytes,
        Contract::RgbaExactColor,
        Mode::Structural,
        Preset::Quick,
    );
    let names = |b: &[u8]| -> Vec<String> {
        bytejenga_png::chunks::scan(b, 100)
            .chunks
            .iter()
            .map(|c| c.name())
            .collect()
    };
    let n1 = names(e1.best_bytes());
    let n2 = names(e2.best_bytes());
    assert!(!n1.contains(&"gAMA".to_string()));
    assert!(n2.contains(&"gAMA".to_string()) && n2.contains(&"cHRM".to_string()));
    assert!(!n2.contains(&"tEXt".to_string()));
    // Even a manual attempt under the color contract fails at the oracle.
    let o = PngOracle::prepare(&f.bytes, Contract::RgbaExactColor, Limits::default()).unwrap();
    assert!(!o.evaluate(e1.best_bytes()).is_pass());
}

#[test]
fn sixteen_bit_kept_at_full_depth() {
    let f = fixtures::sixteen_bit();
    let o = PngOracle::prepare(&f.bytes, Contract::RgbaExact, Limits::default()).unwrap();
    assert_eq!(o.baseline().depth, 16);
    assert_eq!(o.baseline().rgba.len(), 24 * 24 * 8);
}

#[test]
fn apng_and_invalid_inputs_rejected() {
    let a = fixtures::apng();
    assert!(matches!(
        PngOracle::prepare(&a.bytes, Contract::RgbaExact, Limits::default()),
        Err(BaselineError::Unsupported { .. })
    ));
    let f = fixtures::ordinary();
    let truncated = &f.bytes[..f.bytes.len() - 5];
    assert!(matches!(
        PngOracle::prepare(truncated, Contract::RgbaExact, Limits::default()),
        Err(BaselineError::Invalid { .. })
    ));
    let tiny = Limits {
        max_input_bytes: 100,
        ..Limits::default()
    };
    assert!(matches!(
        PngOracle::prepare(&f.bytes, Contract::RgbaExact, tiny),
        Err(BaselineError::Limit { .. })
    ));
}

#[test]
fn decompression_bomb_like_input_bounded() {
    // Valid header claiming a big image with tiny IDAT: limits refuse it
    // before allocation, or decode fails cleanly.
    let mut v = bytejenga_png::chunks::SIGNATURE.to_vec();
    bytejenga_png::chunks::write_chunk(
        &mut v,
        b"IHDR",
        &[0, 0, 0x40, 0, 0, 0, 0x40, 0, 8, 6, 0, 0, 0],
    );
    let z = miniz_oxide::deflate::compress_to_vec_zlib(&vec![0u8; 1 << 16], 9);
    bytejenga_png::chunks::write_chunk(&mut v, b"IDAT", &z);
    bytejenga_png::chunks::write_chunk(&mut v, b"IEND", &[]);
    let lim = Limits {
        max_pixels: 1_000_000,
        ..Limits::default()
    };
    assert!(PngOracle::prepare(&v, Contract::RgbaExact, lim).is_err());
}

#[test]
fn replay_rejects_tampered_manifest() {
    let f = fixtures::metadata_heavy();
    let (e, p) = run(
        &f.bytes,
        Contract::RgbaExact,
        Mode::Structural,
        Preset::Quick,
    );
    let mut moves = e.accepted_moves().to_vec();
    let start = Candidate::original(f.bytes.len() as u64);
    let ok = bytejenga_core::engine::replay_moves(
        &f.bytes,
        p.oracle.as_ref(),
        p.transformer.as_ref(),
        &start,
        &moves,
    )
    .unwrap();
    assert_eq!(&ok, e.best());
    moves[0].size_after += 1;
    assert!(bytejenga_core::engine::replay_moves(
        &f.bytes,
        p.oracle.as_ref(),
        p.transformer.as_ref(),
        &start,
        &moves
    )
    .is_err());
}

#[test]
fn deterministic_fixture_hashes_stable() {
    let a = fixtures::metadata_heavy();
    let b = fixtures::metadata_heavy();
    assert_eq!(a.bytes, b.bytes);
    let (e1, _) = run(
        &a.bytes,
        Contract::RgbaExact,
        Mode::Structural,
        Preset::Balanced,
    );
    let (e2, _) = run(
        &b.bytes,
        Contract::RgbaExact,
        Mode::Structural,
        Preset::Balanced,
    );
    assert_eq!(e1.best_hash(), e2.best_hash());
    assert_eq!(e1.counters(), e2.counters());
}

#[test]
fn decoder_version_pinned_in_lockfile() {
    let lock =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock")).unwrap();
    assert!(lock.contains("name = \"png\"\nversion = \"0.18.1\""));
    assert!(bytejenga_png::DECODER_ID.starts_with("png@0.18.1"));
}

#[test]
fn committed_fixtures_match_generator() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/");
    for f in fixtures::all() {
        let on_disk = std::fs::read(format!("{}{}", dir, f.file_name)).expect(f.file_name);
        assert_eq!(
            on_disk, f.bytes,
            "{} drifted; run scripts/gen-fixtures.sh",
            f.file_name
        );
    }
}
