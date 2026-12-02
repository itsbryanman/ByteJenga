# Threat model

**Assets:** the user's input file (confidentiality, integrity), the user's machine (availability), the honesty of results.

**Untrusted inputs:** PNG files, imported `.jenga.json` manifests, challenge files, file names/metadata displayed in the UI.

| Threat | Mitigation |
|---|---|
| Malformed PNG crashes/overflows the parser | Bounded scanner, checked arithmetic, no allocation proportional to declared lengths, chunk-count limit; property tests over random and mutated inputs. |
| Decompression bombs / huge dimensions | Pixel, canonical-size and decoder-allocation limits checked from IHDR **before** decoding; `png::Limits`; browser limits are lower. |
| Decoder bug/panic | Native: `catch_unwind` → INDETERMINATE (never PASS). Browser: worker isolation; a worker crash leaves the last verified state untouched in the UI and is reported. |
| Input overwritten / clobbered outputs | Output must not exist (checked with `symlink_metadata`, so dangling symlinks count), must not resolve to the input (canonical parent + name, catching symlinks and hard links), written to a temp file and published with `hard_link` (fails if the target appeared), source hash re-checked after the run. |
| Forged manifest claims a result | Manifests are never evidence: replay re-applies every move from the original, re-judges every intermediate, and compares hashes. Budget categories are verified by a deterministic re-run, not by self-reported counters. |
| Terminal escape injection from manifests/challenges | Control characters stripped and length capped before printing. |
| HTML/script injection via metadata (e.g. tEXt keywords) | UI uses `textContent` only; strict CSP (`script-src 'self' 'wasm-unsafe-eval'`, no inline script, `connect-src 'self'`, `object-src 'none'`). |
| Data leakage | No network calls from processing code; no telemetry; e2e test asserts no non-local requests. Reports omit file names by default; share cards omit hashes (hashes can identify known files). |
| Code execution via plugins | No plugins, no custom oracles, nothing executed from manifests. Uploaded files are never executed. |

**Out of scope / not provided:** OS-level sandboxing of the native decoder (it runs in-process), protection against a malicious local user, timing side channels.
