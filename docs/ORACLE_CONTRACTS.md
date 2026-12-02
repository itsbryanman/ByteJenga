# Preservation contracts

`Oracle(original_reference, candidate) -> PASS | FAIL | INDETERMINATE`. Only PASS is ever accepted.
Decoder crashes (caught panics), limit hits and decoder errors are never passes.

| Contract id | Title | Passes when |
|---|---|---|
| `png-rgba-exact-v1` (default) | Same exact pixels | Strict structure ✔, decodes ✔, same width/height/sample depth, canonical RGBA bytes identical to the original's (exact byte comparison, not only a hash). |
| `png-rgba-exact-color-v1` | Same exact pixels + color metadata | All of the above **and** the ordered `(type, data)` list of `gAMA cHRM sRGB iCCP cICP mDCV cLLI sBIT pHYs eXIf` chunks is byte-identical. |
| `png-decodable-v1` | Still decodes | Strict structure ✔ and decodes ✔. Pixels may change. **Not** an equivalence contract; labeled as such everywhere. |

## Strict structure policy (all contracts)

Signature; every chunk length ≤ 2³¹−1 and inside the file; chunk type bytes ASCII letters, reserved bit clear; **every CRC correct**;
IHDR first (13 bytes, valid depth/color combination, compression/filter 0, interlace 0/1); dimension/pixel/decoded-size limits checked
**before** decoding; singletons not duplicated; IDAT present and consecutive; PLTE rules (required for indexed, forbidden for grayscale, entry
count vs bit depth); ordering rules for cHRM/gAMA/iCCP/sBIT/sRGB/cICP (before PLTE and IDAT), tRNS/bKGD/hIST (after PLTE, before IDAT),
pHYs/sPLT/eXIf/mDCV/cLLI (before IDAT); tRNS/bKGD/hIST lengths; not both sRGB and iCCP; no unknown critical chunks; IEND last and empty;
**no trailing bytes**; APNG chunks (`acTL fcTL fdAT`) rejected.

## Canonical raster

Decoded by `png@0.18.1` with `Transformations::EXPAND` (palette → RGB(A), tRNS → alpha, low bit depths → 8), Adler-32 and CRC checking on,
`finish()` called to read through IEND. Converted to RGBA with 8-bit or **16-bit big-endian** samples (16-bit is never truncated).
Gray → R=G=B. Fully transparent pixels keep their hidden RGB values and those are compared.

Signature: `sha256("bjrgba1\0" ‖ width ‖ height ‖ depth ‖ sha256(rgba))`.

## What exact raster does *not* promise

Identical appearance everywhere. gAMA/cHRM/iCCP/sRGB/cICP may change rendering in color-managed viewers, eXIf may carry orientation,
pHYs carries physical size. Use `png-rgba-exact-color-v1` to keep them.

## Baseline

The original must pass the strict policy and decode, or the run stops (`exit 20`/`21`). Changing the contract starts a separate run from the original;
acceptances are never reused across contracts (the cache key includes contract, decoder, adapter, original hash and limits).
