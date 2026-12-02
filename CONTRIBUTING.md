# Contributing

Thanks for helping build ByteJenga.

## Setup

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-pack
cargo test
cd crates/bytejenga-wasm && wasm-pack build --release --target web --out-dir ../../web/pkg --no-typescript && cd ../..
cargo build --release -p bytejenga-cli
cd web && npm ci && npx playwright install chromium && node tests/parity.mjs && npx playwright test
```

## Ground rules

1. **No fabricated results.** Every number in docs or UI must come from a real run. Benchmarks are regenerated with `benchmarks/run.py`.
2. **Never weaken a contract to get a better score.** New behavior gets a new versioned contract id.
3. **Determinism.** Same input + contract + versions + config + budget ⇒ same move sequence. Don't iterate hash maps in search logic.
4. **Every accepted candidate is judged by the oracle.** Caches may only skip work, never decide.
5. **Untrusted input everywhere:** checked arithmetic, bounded allocations, `textContent` (never `innerHTML`) in the UI.
6. Keep `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and all tests green. Add tests with every change.
7. If you change the fixture generator, run `scripts/gen-fixtures.sh` and update challenge hashes.

## New formats

A new adapter (ZIP, WAV, …) needs: a threat model section, strict baseline validation, exact comparison semantics, limits, fixtures, contracts with versioned ids, and tests — before it is advertised.

## Challenge submissions

Open a PR adding your `.jenga.json` and candidate under `challenges/results/<challenge-id>/`. CI-style check: `bytejenga verify-challenge …`. Scores only compare within the same input, contract, mode and budget category.
