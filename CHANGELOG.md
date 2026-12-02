# Changelog

## 0.1.0 — 2026-12-02

First public release.

- Core: piece-table candidates with exact byte provenance; resumable, deterministic reducer (hierarchical group deletion + contiguous range reducer); bounded verdict cache; history with undo/branch; reports, replay and independent final verification; claims only when actually verified.
- PNG adapter: bounded strict chunk parser (CRCs, ordering, limits, APNG/trailing-data rejection); contracts `png-rgba-exact-v1`, `png-rgba-exact-color-v1`, `png-decodable-v1`; 8/16-bit canonical RGBA; Mode A pure removal and Mode B structural removal (chunk deletion, IDAT merge with length/CRC repair); deterministic fixture generator.
- CLI: `inspect`, `minimize`, `verify`, `replay`, `demo`, `verify-challenge`, `card`; stable exit codes; no-clobber atomic output; input/output alias refusal; Ctrl-C keeps the best verified result.
- Playground: WASM core in a Web Worker; live byte map with zoom and hex inspector; actual candidate preview; manual removals; undo/branch history; paced real execution; export of PNG, report and share card; strict CSP; no network use.
- Three challenges, benchmarks against metadata stripping and Oxipng, docs (architecture, contracts, threat model, replay format, prior art, limitations).
