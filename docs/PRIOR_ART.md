# Prior art

The algorithms here are established. Deleting chunks and re-running a decoder is **not** new. What follows is a starting list, not an exhaustive survey;
a systematic search of GitHub, Hacker News, Reddit and arXiv for interactive file reducers has **not** been completed yet — contributions welcome.

| Work | Relation |
|---|---|
| Zeller & Hildebrandt, *Simplifying and Isolating Failure-Inducing Input* (TSE 2002) — delta debugging, `ddmin`, 1-minimality | Core idea of our group splitting and of the "single-unit irreducible" claim. https://www.st.cs.uni-saarland.de/papers/tse2002/ |
| Misherghi & Su, *HDD: Hierarchical Delta Debugging* (ICSE 2006) | Reduce over structure (here: chunks) before raw bytes. |
| `afl-tmin` (AFL) | Oracle-preserving byte-range minimization of test inputs; our range reducer is similar in spirit. ByteJenga deliberately ships no crash/exploit-preserving oracle. https://github.com/google/AFL/blob/master/afl-tmin.c |
| C-Reduce / Delta | Interestingness-test-driven reduction of source/test cases. https://github.com/csmith-project/creduce |
| Picire | Delta-debugging library implementations. https://github.com/renatahodovan/picire |
| Oxipng | Mature lossless PNG optimizer (re-encodes). The baseline for "smaller PNG"; it is a different category from pure deletion. https://github.com/oxipng/oxipng |
| pngcheck, pngcrush/`pngcrush -rem`, exiftool, ImageMagick `-strip` | Inspection and metadata stripping tools that overlap with Mode B's typical outcome. |
| W3C PNG Specification (Third Edition) | Format rules used by the strict validator. https://www.w3.org/TR/png-3/ |

**Differentiation hypothesis (not a novelty claim):** an accessible, live, byte-origin-aware *lab* — explicit equivalence contracts, every attempt
visible, pure vs repaired results kept apart, manual moves with undo/branch, and replayable, verifiable challenge results.
