# Limitations

* **PNG only**, static images only. APNG is rejected. Interlaced (Adam7) PNGs are supported (checked manually against Pillow); no interlaced fixture is committed yet.
* **Trailing data after IEND is rejected** by the strict policy, so files with appended data cannot be used as originals.
* **One decoder** (`png@0.18.1`). There is no independent second-decoder "portability" mode yet; other decoders may accept or render candidates differently.
* Exact raster ≠ identical appearance: color/gamma/ICC/orientation metadata is ignored unless you choose `png-rgba-exact-color-v1`.
* Results are **local optima** of the named strategy; not globally smallest; rejected bytes are not proven essential.
* Ordinary encoder output usually has little removable data (0–1.5% in our benchmarks). Big reductions come from metadata-heavy files; the demo file is constructed that way on purpose.
* Mode B currently has two rules (delete chunk, merge IDAT). Mode C (re-encoding) is not implemented.
* Native decoding runs in-process (panics are caught; there is no OS sandbox).
* Browser limits: 8 MiB input, 16 M pixels. Very fast unpaced runs batch UI updates (events are still shown in order).
* No hosted leaderboard. Challenge results are verified locally with `verify-challenge`.
* A wall-time limit (`--max-time-ms`) makes the explored prefix timing-dependent; budgeted challenges therefore require runs without one.
