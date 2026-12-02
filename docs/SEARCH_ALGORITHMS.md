# Search algorithms

Classical, deterministic, inspired by delta debugging (Zeller & Hildebrandt), hierarchical delta debugging and afl-tmin. No randomness, no ML.

## Phase 1 — hierarchical group deletion (both modes)

```text
units ← transformer.units(best)            # deterministic file order
stack ← [units]
while stack not empty and budget remains:
    G ← pop(stack)
    trial ← apply(best, G); skip unless |trial| < |best|
    if oracle(trial) == PASS: best ← trial            # accept, log, history node
    elif |G| > 1: push(second half); push(first half) # split, first half next
if any acceptance in this pass and passes < max_passes: re-enumerate units, repeat
```

## Phase 2 — contiguous range reducer (pure mode, Balanced/Exhaustive)

Granularity `k` starts at the largest power of two ≤ n/2 and halves down to 64 (Balanced) or 1 (Exhaustive). At each `k` the candidate is
swept left to right deleting `[pos, pos+k)`; an accepted deletion keeps `pos` (the next bytes slid into place); a sweep with acceptances is
repeated at the same `k`.

## Presets

| Preset | Attempts | Passes | Range reducer |
|---|---:|---:|---|
| Quick | 200 | 4 | — |
| Balanced | 2,000 | 8 | pure mode, down to 64 B |
| Exhaustive (budgeted) | 20,000 | 32 | pure mode, down to 1 B |

"Exhaustive" means exhaustive over the named moves **within the budget** — never all byte subsets.

## Claims and their conditions

* `single_unit_irreducible`: the last unit pass accepted nothing, had no indeterminate verdicts and no skipped singletons, the search
  completed, and no later phase changed the candidate. Then every eligible unit was tested *individually against the final candidate*.
* `single_byte_irreducible`: the final sweep at k = 1 accepted nothing, with no indeterminate/skipped positions.
* Any budget/time/cancel stop clears all claims. A failed verification clears all claims.

## Known limits (by design of the problem)

* The predicate is not monotone: two removals may only work together (or only separately). A tiny-space test enumerates all subsets to show the heuristic can miss the optimum.
* A rejected removal does not prove bytes globally essential. A local optimum is not a global minimum. Order, repair rules and decoder choice change results.

## Accounting

`attempts` = judged trials (oracle evaluations + cache hits); `skipped` = inapplicable or non-shrinking moves, never judged.
The verdict cache is bounded (cleared at capacity) and keyed by oracle configuration + candidate SHA-256; correctness never depends on it.
