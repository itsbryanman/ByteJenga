# Progress

## Done (0.1.0)

| Area | Status | Evidence |
|---|---|---|
| Phase 1 vertical slice (parse, remove chunk, verify exact raster, reject harmful removal, input untouched) | ✅ | `cargo test -p bytejenga-png`, `cargo test -p bytejenga-cli` |
| Phase 2 reducer, modes A/B, provenance, cache, budgets, cancellation, CLI, reports, replay | ✅ | 44 Rust tests |
| Phase 3 browser: worker + WASM, byte map, preview, inspector, manual moves, undo/branch, export | ✅ | 4 Playwright tests |
| Native/WASM parity | ✅ | `node web/tests/parity.mjs`: 20/20 identical |
| Phase 4 replay schema, challenges, share card, deterministic demo | ✅ | `verify-challenge` tests, `bytejenga demo` |
| Phase 5 benchmarks, CI, release binaries, static web build, docs | ✅ | `benchmarks/RESULTS.md`, `.github/workflows/` |

## Measured results (from real runs)

- Constructed Jenga Tower fixture, structural, exact: 65,662 → 31,113 bytes (52.6%), 19 attempts, verified, replay reproduces hash.
- Ordinary encoder outputs: 0–1.5% (see docs/BENCHMARKS.md). `ordinary-plain.png`: 0 bytes removed (honest no-improvement).
- Interlaced 16-bit ImageMagick PNG: minimized and verified; Pillow confirms identical pixels.

## Commands

```sh
cargo fmt --all --check && cargo clippy --all-targets -- -D warnings && cargo test
cargo build --release -p bytejenga-cli && ./target/release/bytejenga demo --output-dir /tmp/bj-demo
cd crates/bytejenga-wasm && wasm-pack build --release --target web --out-dir ../../web/pkg --no-typescript
cd web && node tests/parity.mjs && npx playwright test && node scripts/serve.mjs .
python3 benchmarks/run.py > benchmarks/RESULTS.md
```

## Remaining / ideas

- Independent second decoder ("portability" contract), e.g. zune-png, with per-decoder baselines.
- Peak-memory and cancellation-latency columns in the benchmark script.
- Interlaced and grayscale-alpha fixtures committed to `fixtures/`.
- A broader prior-art survey (HN/Reddit/arXiv) — see docs/PRIOR_ART.md.
- More Mode B rules (e.g. trimming tRNS trailing opaque entries with repair), ZIP/WAV adapters (Phase 6).

## Known issues

- Unpaced browser runs batch rendering; very long runs show the last 3,000 attempts on the timeline and the last 250 in the log (counters are complete).
- The share card in the browser omits hashes; the CLI `card --include-hashes` adds them only on request.
