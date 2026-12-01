# Why the Rust module is slower than the built-in: measurements

Data for section 3.16 of [RESULTS.md](../../../RESULTS.md). Same Graviton3 host, core pinning and `bench.py` as the main benchmark.

| File | What it holds |
|---|---|
| `b-fast-<round>.json` | The built-in, three rounds. |
| `b-rust3-<round>.json` | The Rust module as built by default, three rounds interleaved with the others. |
| `b-rust3lse-<round>.json` | The same source built with `RUSTFLAGS="-C target-feature=+lse"`, so atomic operations are inline instructions. The median change over 62 operations is 1.00×. |
| `pathmiss.py` | Reads one element of a 100,000-integer array 200,000 times with the same path, then with a new path each call, and prints `usec_per_call` from `INFO commandstats`. |
| `profiles/<operation>-<c or rust>.out` | `perf` user-space samples of the server for one command in a loop: `set` and `get` of the whole profile document, `setobj` (`JSON.SET key $.address <object>`) and `incr` (`JSON.NUMINCRBY key $.age 1`). |
