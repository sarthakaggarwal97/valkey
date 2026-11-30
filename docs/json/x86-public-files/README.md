# x86-64 run on public JSON files: raw results

Data for section 3.13 of [RESULTS.md](../RESULTS.md). A second harness, written and run separately from the main benchmark: 18 public JSON files (309 bytes to 3.3 MB), 29 kinds of command, 531 operations, on a 48-vCPU Intel Xeon Platinum 8275CL host. The server is pinned to two cores, the client to a third, over a unix socket. Times are server-side microseconds per call from `INFO commandstats`.

| Directory | What it holds |
|---|---|
| `stock-tuned-builtin/` | Three interleaved rounds each of the built-in (`c-builtin`), valkey-json at 60cfc5c (`cpp-base`) and valkey-json tuned in place at da593d1 (`cpp-tuned`). |
| `same-server/` | The same three on one jemalloc server binary, for 6 of the files (179 operations). In the main run the two modules were loaded into a libc-malloc server. |
| `rust-and-fast-descent/` | Three rounds in one file per build: the built-in, the fast-descent branch (`c-fast`), a Rust port of the built-in's storage design (`rust-v3`) and an earlier Rust module (`rust-v2`). |

File paths inside the results are shortened to `<workspace>/...`. `python3 summary.py` recomputes the figures quoted in RESULTS.md.
