<div align="center">

<img src="web/public/favicon.svg" width="84" alt="ByteJenga logo">

# BYTEJENGA

### Pull the bytes. Keep the file standing.

**Drop in an image and watch the software remove parts of the file while verifying that its decoded pixels remain identical.<br>Then try to beat the reducer yourself.**

[![CI](https://img.shields.io/github/actions/workflow/status/itsbryanman/ByteJenga/ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white&label=CI)](https://github.com/itsbryanman/ByteJenga/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/itsbryanman/ByteJenga?style=for-the-badge&logo=github&color=2bd4e0&labelColor=0b0d10)](https://github.com/itsbryanman/ByteJenga/releases/latest)
[![Playground](https://img.shields.io/badge/playground-live-2bd4e0?style=for-the-badge&logo=webassembly&logoColor=white&labelColor=0b0d10)](https://itsbryanman.github.io/ByteJenga/)
[![License: MIT](https://img.shields.io/badge/license-MIT-a77bff?style=for-the-badge&labelColor=0b0d10)](LICENSE)

[![Rust](https://img.shields.io/badge/Rust-core-f74c00?style=flat-square&logo=rust&logoColor=white)](crates/bytejenga-core)
[![WebAssembly](https://img.shields.io/badge/WebAssembly-same%20core%20in%20browser-654ff0?style=flat-square&logo=webassembly&logoColor=white)](crates/bytejenga-wasm)
[![Tests](https://img.shields.io/badge/tests-44%20rust%20·%2020%20parity%20·%204%20e2e-2bd4e0?style=flat-square&logo=checkmarx&logoColor=white)](#testing)
[![Zero AI/ML](https://img.shields.io/badge/AI%2FML-zero-f0a43a?style=flat-square&logo=probot&logoColor=white)](#what-it-isnt)
[![Local-first](https://img.shields.io/badge/uploads-none-2bd4e0?style=flat-square&logo=icloud&logoColor=white)](docs/THREAT_MODEL.md)
[![Telemetry](https://img.shields.io/badge/telemetry-none-2bd4e0?style=flat-square&logo=shield&logoColor=white)](docs/THREAT_MODEL.md)
[![Deterministic](https://img.shields.io/badge/results-replayable-a77bff?style=flat-square&logo=databricks&logoColor=white)](docs/REPLAY_FORMAT.md)
[![PNG spec](https://img.shields.io/badge/PNG-W3C%203rd%20ed.-ff4d5e?style=flat-square&logo=w3c&logoColor=white)](https://www.w3.org/TR/png-3/)

[**Try the playground**](https://itsbryanman.github.io/ByteJenga/) · [Download](https://github.com/itsbryanman/ByteJenga/releases/latest) · [Quickstart](#quickstart) · [How it works](#how-it-works) · [Benchmarks](docs/BENCHMARKS.md) · [Limitations](#limitations)

<img src="docs/media/demo.gif" width="860" alt="ByteJenga removing metadata chunks from a PNG while the decoded preview stays identical">

<sub>A real recording of the playground on the <b>constructed</b> Jenga Tower challenge, paced at 8 then 120 attempts/s so each real attempt is visible. Nothing is replayed or pre-computed.</sub>

</div>

---

## What this is

I wanted to know how much of a file you can rip out before it stops being the same file. So you pick what has to survive (say, the exact pixels of a PNG), and ByteJenga starts pulling pieces out. Every time it removes something, it decodes the result and compares it to the original. If anything changed, the removal gets thrown out and you see it flash red. If nothing changed, it stays out.

Here's what a run on the demo file looks like:

```text
BYTEJENGA / THE FILE SURVIVAL LAB
Input                 jenga-tower-metadata-heavy.png
Original              65,662 bytes
Current candidate     31,113 bytes
Removed original      34,557 bytes
Generated (repairs)   8 bytes
Net savings           52.6%
Preservation          png-rgba-exact-v1 — Same exact pixels
Decoder               png@0.18.1 (EXPAND, adler32+crc checked)
Search mode           Mode B: structural deletion with repair
Attempts              19 (accepted 2, rejected 17, indeterminate 0, cache hits 1)
Status                candidate verified; search completed
Claim                 every single eligible unit was tested against the final candidate and rejected
```

That's real output from `bytejenga demo`. Fair warning: the demo file is stuffed with junk metadata on purpose. Normal PNGs barely shrink at all (see [benchmarks](#benchmarks)).

## Features

- A live map of the original file. Each cell is a chunk of bytes, colored by whether it survived, got removed, was tried and rejected, or hasn't been tested yet. You can zoom in and click any cell to see the hex.
- Real checks, not guesses. Every candidate has to pass strict PNG validation (all the CRCs, chunk order, size limits), decode with `png` 0.18.1, and produce byte-for-byte the same RGBA (8 or 16 bit). If the decoder crashes or hits a limit, that counts as a fail, never a pass.
- It tracks where every byte came from. Anything ByteJenga had to rewrite (like a new length or CRC after merging chunks) is recorded and shown separately in purple, so you always know what's original.
- Two modes, kept separate. Pure mode only deletes bytes, so the result is always a subsequence of the original. Structural mode deletes whole chunks and fixes up the framing, and it tells you exactly what it fixed.
- You can play too. Click any region and try removing it yourself, undo, jump back to an earlier version, and run the search again from there.
- Results you can check. Export a `.jenga.json` report and `bytejenga replay` will redo every step from the original and re-check each one. Edit the report and it gets rejected.
- Challenges. There are a few shared files with fixed rules, and `verify-challenge` checks anyone's submission.
- Same code everywhere. The CLI and the browser run the exact same Rust code (the browser uses WebAssembly), and there's a test that makes sure they get identical results.
- Nothing leaves your machine. No uploads, no accounts, no tracking, no server.

## Quickstart

### Playground (no install)

Open **https://itsbryanman.github.io/ByteJenga/**, click **Jenga Tower challenge**, then **Start pulling**. Or drop in your own PNG (up to 8 MiB). It all runs in your browser tab.

Run it locally:

```sh
git clone https://github.com/itsbryanman/ByteJenga && cd bytejenga
cd crates/bytejenga-wasm && wasm-pack build --release --target web --out-dir ../../web/pkg --no-typescript && cd ../..
node web/scripts/serve.mjs web        # → http://127.0.0.1:8080/
```

### CLI

Grab a prebuilt binary from [Releases](https://github.com/itsbryanman/ByteJenga/releases/latest), or build it:

```sh
cargo install --git https://github.com/itsbryanman/ByteJenga bytejenga-cli
# or: cargo build --release -p bytejenga-cli  →  target/release/bytejenga
```

```sh
bytejenga demo --output-dir ./bytejenga-demo                 # fixtures + a real verified run
bytejenga inspect photo.png                                  # chunk table, CRCs, baseline status
bytejenga minimize photo.png --preserve png-rgba-exact --mode structural \
  --preset balanced --output photo.jenga.png --report experiment.jenga.json
bytejenga minimize photo.png --mode pure --max-attempts 2000 --output photo.pure.png
bytejenga verify --original photo.png --candidate photo.jenga.png --contract png-rgba-exact
bytejenga replay --original photo.png --manifest experiment.jenga.json --output replayed.png
bytejenga verify-challenge --challenge challenges/01-jenga-tower.challenge.json \
  --original fixtures/jenga-tower-metadata-heavy.png --candidate mine.png --manifest mine.jenga.json
bytejenga card --manifest experiment.jenga.json             # privacy-preserving share card
```

Every command supports `--json`. ByteJenga **never overwrites** anything: existing outputs, symlinks/hard links to the input and dangling links are refused; outputs are published atomically and the input hash is re-checked after the run.

<details>
<summary><b>Exit codes</b></summary>

| Code | Meaning |
|---:|---|
| 0 | Verified result written; search completed |
| 10 | Verified result written; stopped by attempt budget / time limit (search incomplete) |
| 11 | Cancelled (Ctrl-C); best verified result written |
| 20 | Input invalid under the strict policy, or unsupported (e.g. APNG) |
| 21 | Input rejected by resource limits |
| 30 | Verification / replay failed, nothing written |
| 40 | Output refused or I/O error |
| 2 | Usage error · 70 internal error |

</details>

## How it works

```mermaid
flowchart LR
    A[original.png] --> B{Baseline<br/>strict parse + decode}
    B -- invalid / APNG / too big --> X[stop: exit 20/21]
    B --> C[Regions<br/>signature · chunks · fields]
    C --> D[Search planner<br/>group deletion → split on failure<br/>→ range reducer]
    D --> E[Trial candidate<br/>piece table + repairs]
    E --> F{Oracle<br/>structure → decode → exact compare}
    F -- PASS --> G[accept · history node · event]
    F -- FAIL / INDETERMINATE --> H[reject · split group]
    G --> D
    H --> D
    G --> I[final: fresh re-verify + replay + subsequence check]
    I --> J[candidate.png + .jenga.json]
```

### Preservation contracts

| Contract | Meaning |
|---|---|
| `png-rgba-exact-v1` *(default)* | Same width, height, sample depth and canonical RGBA samples, including RGB hidden under fully transparent pixels. |
| `png-rgba-exact-color-v1` | Exact raster **plus** byte-identical `gAMA cHRM sRGB iCCP cICP mDCV cLLI sBIT pHYs eXIf`. |
| `png-decodable-v1` | Strict structure and successful decode only. Pixels may change, so this one doesn't promise the same image. |

Exact raster equality is **not** a promise of identical appearance everywhere: ICC profiles, gamma and orientation can matter. That is what the color contract is for. Details: [ORACLE_CONTRACTS.md](docs/ORACLE_CONTRACTS.md).

### Transformation modes

| Mode | Allowed | Result |
|---|---|---|
| **A · Pure removal** (`--mode pure`) | Delete original bytes/ranges only. No length/CRC/payload edits. | A byte subsequence of the input, verified independently. |
| **B · Structural + repair** (`--mode structural`) | Delete whole chunks; merge consecutive IDATs regenerating length + CRC. | Repairs listed per move with rule ids and bytes. |
| C · Semantic rewriting | Not implemented. Re-encoding is a different thing (that's what Oxipng does). | n/a |

### Search

It tries removing big groups of chunks first and splits a group in half whenever that fails. In pure mode it then tries cutting raw byte ranges, starting big and halving down to 64 bytes (Balanced) or 1 byte (Exhaustive). Quick stops at 200 attempts, Balanced at 2,000, Exhaustive at 20,000. Results are the best it found within those limits, not a proven minimum. It only says "nothing else can be removed" if it actually re-tested every single option against the final file. [SEARCH_ALGORITHMS.md](docs/SEARCH_ALGORITHMS.md)

## Benchmarks

Measured by [`benchmarks/run.py`](benchmarks/run.py) (contract `png-rgba-exact-v1`, preset `balanced`). Inputs are PNGs written by ffmpeg, ImageMagick and Pillow from synthetic patterns, plus repository fixtures.

| Input | Original | ByteJenga B | ByteJenga A | metadata strip¹ | Oxipng −o2² |
|---|---:|---:|---:|---:|---:|
| `ffmpeg-mandelbrot.png` | 237,708 | **237,003** (0.3%) | 237,687 | 237,024 | 182,365 |
| `ffmpeg-testsrc2.png` | 39,358 | **39,229** (0.3%) | 39,337 | 39,250 | 29,394 |
| `magick-gradient-text.png` | 15,502 | 15,271 (1.5%) | 15,271 | 15,271 | 11,302 |
| `magick-plasma.png` | 1,048,248 | 1,047,664 (0.1%) | 1,048,036 | 1,047,664 | 1,041,736 |
| `pillow-palette-optimized.png` | 1,872 | 1,872 (0%) | 1,872 | 1,857 | 1,533 |
| `pillow-rgba-default.png` | 4,022 | 4,022 (0%) | 4,022 | 4,022 | 3,401 |
| `jenga-tower-metadata-heavy.png` *(constructed)* | 65,662 | 31,113 (52.6%) | 31,197 | 31,134 | 28,072 |

<sub>¹ <code>oxipng --nz --nx --strip safe</code> (no recompression). ² <code>oxipng -o 2 --strip safe</code> re-encodes the image stream, which is a different category than deletion, shown for context. All outputs decode to identical pixels. Full table, environment and commands: <a href="docs/BENCHMARKS.md">docs/BENCHMARKS.md</a>.</sub>

Short version: there usually isn't much you can delete from a normal PNG without changing the pixels, and ByteJenga will tell you that instead of making up a number. The fun part is seeing which bytes matter and why the rest get rejected.

## Testing

```sh
cargo test                                   # 44 tests: piece table, engine, parser, oracle, CLI safety, replay, property tests
cd web && npm ci && npx playwright install chromium
node tests/parity.mjs                        # 20 native-vs-WASM runs: identical hashes, sizes and attempt counts
npx playwright test                          # 4 browser e2e tests: run, export → native verify, manual reject, cancel, mobile, no network
```

Includes property tests (random removals keep provenance valid; random/mutated inputs never panic the parser), a tiny-space exhaustive reference showing where the heuristic misses the global optimum, tamper tests for manifests, and alias tests (symlinks, hard links, dangling links) for output safety.

## What it isn't

It's not a compressor, a metadata stripper, a fuzzer or a repair tool. If you just want smaller PNGs, use a real optimizer. This is more of a lab for poking at file formats and seeing what actually matters. There's no AI or ML in here, just plain search. And it's not meant for sneaking stuff past scanners; there's no mode that preserves crashes or exploits, and there won't be.

## Limitations

PNG only (static; APNG rejected; trailing data after IEND rejected) · single decoder (`png@0.18.1`) · local optima, not global minima · a rejected removal doesn't prove bytes essential · exact raster ignores color metadata unless you pick the color contract · Mode C not implemented. Full list: [LIMITATIONS.md](docs/LIMITATIONS.md).

## Project layout

```text
crates/bytejenga-core   format-agnostic engine: piece table, regions, oracle/transformer traits, search, cache, history, reports, replay
crates/bytejenga-png    strict chunk parser, contracts + oracle, regions, structural transforms, fixture generator
crates/bytejenga-cli    `bytejenga` binary: inspect, minimize, verify, replay, demo, verify-challenge, card
crates/bytejenga-wasm   wasm-bindgen Lab used by the playground worker
web/                    static playground (no bundler): index.html, src/{app,worker}.js, Playwright tests
fixtures/ challenges/   deterministic, project-owned PNGs and challenge definitions
benchmarks/ docs/       reproducible benchmarks; architecture, contracts, threat model, replay format
```

## Docs

[Architecture](docs/ARCHITECTURE.md) · [Oracle contracts](docs/ORACLE_CONTRACTS.md) · [Transformations](docs/TRANSFORMATIONS.md) · [Byte provenance](docs/BYTE_PROVENANCE.md) · [Search algorithms](docs/SEARCH_ALGORITHMS.md) · [Threat model](docs/THREAT_MODEL.md) · [Replay format](docs/REPLAY_FORMAT.md) · [Benchmarks](docs/BENCHMARKS.md) · [Limitations](docs/LIMITATIONS.md) · [Security](SECURITY.md) · [Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md)

## License

[MIT](LICENSE). All fixtures and demo images are procedurally generated by this project.
