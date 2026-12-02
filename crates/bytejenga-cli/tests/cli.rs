//! CLI integration tests: exit codes, safe output, input integrity, replay.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_bytejenga"))
}

fn run(args: &[&str], cwd: &Path) -> (i32, String, String) {
    let o = Command::new(bin())
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

fn setup() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let (code, _, err) = run(&["demo", "--output-dir", "demo"], d.path());
    assert_eq!(code, 0, "{}", err);
    d
}

#[test]
fn minimize_writes_verified_output_and_keeps_input() {
    let d = setup();
    let p = d.path();
    let input = p.join("demo/jenga-tower-metadata-heavy.png");
    let before = std::fs::read(&input).unwrap();
    let (code, out, err) = run(
        &[
            "minimize",
            "demo/jenga-tower-metadata-heavy.png",
            "--output",
            "out.png",
            "--report",
            "out.jenga.json",
            "--json",
        ],
        p,
    );
    assert_eq!(code, 0, "{}", err);
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["verification"]["verified"], true);
    assert_eq!(std::fs::read(&input).unwrap(), before, "input changed");
    let outb = std::fs::read(p.join("out.png")).unwrap();
    assert!(outb.len() < before.len());
    assert_eq!(report["result"]["size"], outb.len() as u64);
    assert!(
        report["input"]["name"].is_null(),
        "file name must be omitted by default"
    );

    let (code, _, _) = run(
        &[
            "verify",
            "--original",
            "demo/jenga-tower-metadata-heavy.png",
            "--candidate",
            "out.png",
        ],
        p,
    );
    assert_eq!(code, 0);
    let (code, _, err) = run(
        &[
            "replay",
            "--original",
            "demo/jenga-tower-metadata-heavy.png",
            "--manifest",
            "out.jenga.json",
            "--output",
            "re.png",
        ],
        p,
    );
    assert_eq!(code, 0, "{}", err);
    assert_eq!(std::fs::read(p.join("re.png")).unwrap(), outb);
}

#[test]
fn tampered_manifest_rejected() {
    let d = setup();
    let p = d.path();
    let (code, _, _) = run(
        &[
            "minimize",
            "demo/palette-trns.png",
            "--output",
            "o.png",
            "--report",
            "o.json",
            "-q",
        ],
        p,
    );
    assert_eq!(code, 0);
    let text = std::fs::read_to_string(p.join("o.json")).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    // Claim a deletion of the tRNS chunk was accepted.
    let moves = v["accepted_moves"].as_array_mut().unwrap();
    moves[0]["candidate_sha256"] = serde_json::json!("sha256:0000");
    std::fs::write(p.join("bad.json"), serde_json::to_string(&v).unwrap()).unwrap();
    let (code, _, err) = run(
        &[
            "replay",
            "--original",
            "demo/palette-trns.png",
            "--manifest",
            "bad.json",
            "--output",
            "x.png",
        ],
        p,
    );
    assert_eq!(code, 30, "{}", err);
    assert!(!p.join("x.png").exists());
    // Wrong original
    let (code, _, _) = run(
        &[
            "replay",
            "--original",
            "demo/gamma-chrm.png",
            "--manifest",
            "o.json",
            "--output",
            "y.png",
        ],
        p,
    );
    assert_eq!(code, 30);
}

#[test]
fn refuses_overwrite_and_aliases() {
    let d = setup();
    let p = d.path();
    let input = "demo/gamma-chrm.png";
    let before = std::fs::read(p.join(input)).unwrap();
    assert_eq!(run(&["minimize", input, "--output", input], p).0, 40);
    std::fs::write(p.join("exists.png"), b"x").unwrap();
    assert_eq!(run(&["minimize", input, "--output", "exists.png"], p).0, 40);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(p.join(input), p.join("link.png")).unwrap();
        assert_eq!(run(&["minimize", input, "--output", "link.png"], p).0, 40);
        std::os::unix::fs::symlink(p.join("nowhere.png"), p.join("dangling.png")).unwrap();
        assert_eq!(
            run(&["minimize", input, "--output", "dangling.png"], p).0,
            40
        );
        assert!(!p.join("nowhere.png").exists());
        std::fs::hard_link(p.join(input), p.join("hard.png")).unwrap();
        assert_eq!(run(&["minimize", input, "--output", "hard.png"], p).0, 40);
    }
    assert_eq!(std::fs::read(p.join(input)).unwrap(), before);
}

#[test]
fn exit_codes_for_bad_inputs_and_budget() {
    let d = setup();
    let p = d.path();
    assert_eq!(
        run(
            &["minimize", "demo/animated.apng.png", "--output", "a.png"],
            p
        )
        .0,
        20
    );
    std::fs::write(
        p.join("trunc.png"),
        &std::fs::read(p.join("demo/ordinary-plain.png")).unwrap()[..100],
    )
    .unwrap();
    assert_eq!(
        run(&["minimize", "trunc.png", "--output", "t.png"], p).0,
        20
    );
    assert_eq!(
        run(&["minimize", "missing.png", "--output", "m.png"], p).0,
        40
    );
    assert_eq!(run(&["minimize", "demo", "--output", "m.png"], p).0, 40);
    let (code, _, _) = run(
        &[
            "minimize",
            "demo/jenga-tower-metadata-heavy.png",
            "--output",
            "b.png",
            "--max-attempts",
            "1",
            "-q",
        ],
        p,
    );
    assert_eq!(code, 10);
    assert!(
        p.join("b.png").exists(),
        "best verified result is written on budget stop"
    );
    assert_eq!(
        run(
            &[
                "minimize",
                "demo/gamma-chrm.png",
                "--output",
                "c.png",
                "--preserve",
                "nope"
            ],
            p
        )
        .0,
        2
    );
}

#[test]
fn verify_rejects_pixel_changes() {
    let d = setup();
    let p = d.path();
    let (code, out, _) = run(
        &[
            "verify",
            "--original",
            "demo/gamma-chrm.png",
            "--candidate",
            "demo/ordinary-plain.png",
        ],
        p,
    );
    assert_eq!(code, 30);
    assert!(out.contains("FAIL"));
}

#[test]
fn challenge_verification() {
    let d = setup();
    let p = d.path();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../challenges/01-jenga-tower.challenge.json");
    let ch = root.to_str().unwrap();
    let (code, _, err) = run(
        &[
            "minimize",
            "demo/jenga-tower-metadata-heavy.png",
            "--output",
            "c.png",
            "--report",
            "c.json",
            "-q",
        ],
        p,
    );
    assert_eq!(code, 0, "{}", err);
    let (code, out, err) = run(
        &[
            "verify-challenge",
            "--challenge",
            ch,
            "--original",
            "demo/jenga-tower-metadata-heavy.png",
            "--candidate",
            "c.png",
            "--manifest",
            "c.json",
        ],
        p,
    );
    assert_eq!(code, 0, "{}{}", out, err);
    // A candidate not produced by the manifest is refused.
    let (code, _, _) = run(
        &[
            "verify-challenge",
            "--challenge",
            ch,
            "--original",
            "demo/jenga-tower-metadata-heavy.png",
            "--candidate",
            "demo/jenga-tower-metadata-heavy.png",
            "--manifest",
            "c.json",
        ],
        p,
    );
    assert_eq!(code, 30);
}

#[test]
fn budgeted_challenge_rerun_and_escape_sanitizing() {
    let d = setup();
    let p = d.path();
    let ch = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../challenges/02-jenga-tower-pure.challenge.json");
    let ch = ch.to_str().unwrap();
    let (code, _, err) = run(
        &[
            "minimize",
            "demo/jenga-tower-metadata-heavy.png",
            "--mode",
            "pure",
            "--max-attempts",
            "2000",
            "--output",
            "c.png",
            "--report",
            "c.json",
            "-q",
        ],
        p,
    );
    assert!(code == 0 || code == 10, "{}", err);
    let (code, out, err) = run(
        &[
            "verify-challenge",
            "--challenge",
            ch,
            "--original",
            "demo/jenga-tower-metadata-heavy.png",
            "--candidate",
            "c.png",
            "--manifest",
            "c.json",
        ],
        p,
    );
    assert_eq!(code, 0, "{}{}", out, err);
    assert!(out.contains("budget verified by deterministic re-run"));
    // Self-reported attempt count lowered: still verified by re-run, the
    // count in the manifest is not trusted either way. Raising the config
    // budget above the category is refused.
    let mut v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(p.join("c.json")).unwrap()).unwrap();
    v["search"]["config"]["max_attempts"] = serde_json::json!(5000);
    std::fs::write(p.join("big.json"), v.to_string()).unwrap();
    let (code, _, _) = run(
        &[
            "verify-challenge",
            "--challenge",
            ch,
            "--original",
            "demo/jenga-tower-metadata-heavy.png",
            "--candidate",
            "c.png",
            "--manifest",
            "big.json",
        ],
        p,
    );
    assert_eq!(code, 30);
    // Escape sequences in a challenge title are not echoed.
    let mut c: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(ch).unwrap()).unwrap();
    c["title"] = serde_json::json!("evil\u{1b}[2J title");
    std::fs::write(p.join("evil.json"), c.to_string()).unwrap();
    let (_, out, _) = run(
        &[
            "verify-challenge",
            "--challenge",
            "evil.json",
            "--original",
            "demo/jenga-tower-metadata-heavy.png",
            "--candidate",
            "c.png",
            "--manifest",
            "c.json",
        ],
        p,
    );
    assert!(!out.contains('\u{1b}'));
}
