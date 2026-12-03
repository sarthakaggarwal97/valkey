# Why the Rust module is slower than the built-in: measurements

Data for section 3.16 of [RESULTS.md](../../../RESULTS.md). Same Graviton3 host, core pinning and `bench.py` as the main benchmark.

| File | What it holds |
|---|---|
| `b-fast-<round>.json` | The built-in, three rounds. |
| `b-rust3-<round>.json` | The Rust module as built by default, three rounds interleaved with the others. |
| `b-rust3lse-<round>.json` | The same source built with `RUSTFLAGS="-C target-feature=+lse"`, so atomic operations are inline instructions. The median change over 62 operations is 1.00×. |
| `pathmiss.py` | Reads one element of a 100,000-integer array 200,000 times with the same path, then with a new path each call, and prints `usec_per_call` from `INFO commandstats`. |
| `profiles/<operation>-<c or rust>.out` | Before the tuning: `perf` user-space samples of the server for one command in a loop: `set` and `get` of the whole profile document, `setobj` (`JSON.SET key $.address <object>`) and `incr` (`JSON.NUMINCRBY key $.age 1`). |
| `tuned-graviton/`, `tuned-x86/` | The tuned module, three interleaved rounds on each host. `b-<side>-<round>.json` is `bench.py` and `v2-<label>.r<round>.json` is the public-file benchmark. Sides: `module` or `cpp-base` (valkey-json), `fast` (the built-in), `rust3` or `rust-v3` (the module as first measured), `rust3tuned` or `rust-v3-tuned`. |
| `profiles-tuned/` | After the tuning: the tuned module against the built-in's C linked as a module (`libjson-fd.so`) on the same reference server, ten operations, two rounds. `perf stat` counters per call and `perf record` by library and symbol. `SUMMARY.md` has the tables, `profcmp.py` profiles one side, `profsum.py` summarises, and `run.sh` and `run2.sh` are the runs. |
| `rustcmp.py` | Prints the comparison of section 3.16 from one of those directories: `python3 rustcmp.py tuned-graviton`. |
