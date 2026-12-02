# Architecture

```text
             ┌───────────────────────── bytejenga-core (format-agnostic) ─────────────────────────┐
 input bytes │ Candidate (piece table) ─ Region model ─ Transformer trait ─ Oracle trait          │
     │       │ Engine (resumable state machine: hierarchical group deletion → range reducer)      │
     │       │ Cache (bounded, keyed by oracle config + candidate SHA-256) ─ History (undo/branch) │
     │       │ Report / replay manifest (.jenga.json) ─ replay_moves() ─ verify_final()           │
     │       └──────────────▲───────────────────────────────▲─────────────────────────────────────┘
     │                      │                               │
     ▼        ┌─────────────┴──────────── bytejenga-png ────┴──────────────┐
  strict      │ bounded chunk scanner + strict validator (CRCs, ordering…) │
  parser ───► │ PngOracle: contracts, canonical RGBA(8|16) via png@0.18.1  │
              │ regions(), StructuralTransformer (delete chunk, merge IDAT)│
              │ fixtures (deterministic generator)                          │
              └──────────────▲──────────────────────────▲───────────────────┘
                             │                          │
              ┌──────────────┴───────┐      ┌───────────┴────────────────────────────┐
              │ bytejenga-cli        │      │ bytejenga-wasm  →  web/ (Web Worker)     │
              │ inspect / minimize / │      │ Lab: step(n, ms), manual_remove,         │
              │ verify / replay /    │      │ checkout (undo/branch), report, preview  │
              │ demo / verify-chall. │      │ app.js: canvas byte map, inspector, log  │
              └──────────────────────┘      └──────────────────────────────────────────┘
```

## Decisions

| Decision | Choice | Why |
|---|---|---|
| Core language | Rust, shared by CLI and browser (WASM) | One implementation of search + oracle; native/WASM parity is tested, not hoped for. |
| Decoder | `png` 0.18.1 (image-rs), pinned with `=` | Maintained, pure Rust, compiles to WASM, has allocation limits. We do not write a PNG/zlib decoder. |
| Frontend | Plain ES modules + Canvas 2D, no bundler | Static, offline-capable, no build toolchain beyond `wasm-pack`. TypeScript was considered; the UI is small enough that the build step was not worth it. |
| Concurrency | Engine is a step-wise state machine | Pause/cancel/step work identically in a CLI loop and in a Web Worker without threads. |
| Hashing | SHA-256 (`sha2`) | Standard, WASM-friendly; used for cache keys, candidate identity and manifests. |
| Persistence | None (no DB, no server) | Local-first; reports are files the user downloads. |

## Data flow of one attempt

1. Strategy proposes a group of units (e.g. "delete tEXt #2 and zTXt #1").
2. `Transformer::apply` builds an immutable trial candidate (pieces + recorded repairs).
3. Trials that are not strictly smaller are skipped (objective monotonicity).
4. Candidate bytes are materialized and hashed; the cache is consulted.
5. `Oracle::evaluate`: size limit → bounded strict structure → decode with limits → canonical raster → exact compare → contract metadata.
6. PASS → accepted, history node, event; otherwise the group is split (ddmin style) and the accepted candidate is untouched.

See [SEARCH_ALGORITHMS.md](SEARCH_ALGORITHMS.md), [ORACLE_CONTRACTS.md](ORACLE_CONTRACTS.md), [BYTE_PROVENANCE.md](BYTE_PROVENANCE.md).
