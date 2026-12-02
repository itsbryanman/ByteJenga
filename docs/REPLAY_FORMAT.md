# `.jenga.json` report / replay manifest (schema `bytejenga-report` v1)

Abridged example (values shortened; run `bytejenga minimize … --report r.jenga.json` for a real one):

```jsonc
{
  "schema": "bytejenga-report", "schema_version": 1,
  "tool": { "name": "bytejenga", "version": "0.1.0" },
  "input": { "name": null, "size": 65662, "sha256": "sha256:…" },        // name omitted unless --include-name
  "contract": { "id": "png-rgba-exact-v1", "description": "…", "decoder_id": "png@0.18.1 (…)", "adapter_id": "…", "transformer_id": "…" },
  "mode": "structural", "mode_note": "…",
  "search": { "config": { "preset": "balanced", "max_attempts": 2000, "max_passes": 8, "range_min_granularity": null, "max_wall_ms": null, "seed": 0, … },
              "strategy": "…", "stop_reason": "completed", "passes_run": 2, "elapsed_ms": 8.1, "determinism": "…" },
  "counters": { "attempts": 19, "oracle_evaluations": 18, "cache_hits": 1, "accepted": 2, "rejected": 17, "indeterminate": 0, "skipped": 0 },
  "result": { "size": 31113, "sha256": "sha256:…", "removed_original_bytes": 34557, "generated_bytes": 8,
              "net_savings_bytes": 34549, "net_savings_percent": 52.6, "pure_subsequence": false, "removed_original_ranges": [[33, 34435], …] },
  "accepted_moves": [
    { "attempt_id": 3, "strategy": "regions/pass-1",
      "units": [ { "op": "delete_structure", "structure": "chunk:tEXt", "original_offset": 89, "original_len": 63 }, … ],
      "labels": ["delete tEXt #1 \"Title\"", …], "repairs": [],
      "size_before": 65662, "size_after": 31209, "candidate_sha256": "sha256:…" },
    { "units": [ { "op": "rewrite", "rewrite": "merge_idat" } ],
      "repairs": [ { "rule": "png-idat-merge-length", "candidate_offset": 33, "bytes": "00007798", "note": "…" }, … ], … }
  ],
  "claims": { "single_unit_irreducible": true, "single_byte_irreducible": false },
  "verification": { "final_status": "pass", "final_reason": "identical canonical RGBA", "replay_reproduced": true,
                    "replay_error": null, "subsequence_verified": null, "verified": true },
  "limitations": [ "…" ]
}
```

Unit ops: `remove_original { ranges: [[start,end],…] }` (pure), `delete_structure { structure, original_offset, original_len }`, `rewrite { rewrite: "merge_idat" }`.

## Replay rules (`bytejenga replay`, `verify-challenge`, browser `replay()`)

1. Size ≤ 64 MiB, schema and version match, ≤ 100,000 moves.
2. Original SHA-256 and size must match `input`.
3. Contract and mode are taken from the manifest; decoders/oracles are never loaded from it.
4. Each move is applied to the previous candidate; every recorded unit must apply, size must strictly drop, the produced hash must equal `candidate_sha256`, and the oracle must PASS.
5. Final hash must equal `result.sha256`; pure mode additionally requires a byte subsequence.

Any discrepancy → exit code 30 and no output file.

# Challenge files (`bytejenga-challenge-v1`)

See [`challenges/`](../challenges). Fields: `id`, `title`, `original_file`, `original_sha256`, `contract`, `mode`, `budget_category`, `max_attempts`, `objective`, `tie_breaking`.
`verify-challenge` checks hash, contract, mode, candidate ↔ manifest, replays, and — for budgeted categories — re-runs the deterministic search with the recorded config.
