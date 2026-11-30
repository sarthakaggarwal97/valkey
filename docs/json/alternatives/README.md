# Alternatives to building JSON in: raw results

Data for section 3.12 of [RESULTS.md](../RESULTS.md). Every run used the same host, core pinning and scripts as the main benchmark, with three interleaved rounds per side.

| Directory | What it holds |
|---|---|
| `loadable/` | The built-in engine linked as a loadable module. Sides: `module` (valkey-json), `so` (loadable), `sosym` (loadable, linked `-Bsymbolic`), `builtin`. `shim.c` is the entry point. `four.out` is the summary. |
| `tuned/` | valkey-json tuned in place (branch [`json-perf-explore`](https://github.com/sarthakaggarwal97/valkey-json/tree/json-perf-explore) of the valkey-json fork). Sides: `module`, `tuned`, `builtin`. `three.out` and `three-workload.out` are the summaries. |
| `scripts/` | `cmp.py` and `cmp_workload.py` print the tuned summaries, `four.py` the loadable one. `workload.py` is the real-dataset benchmark and `report_workload.py` its two-sided report. |

Files named `b-<side>-<round>.json` come from `bench.py` (69 JSON operations, memory, save and load). Files named `w-<side>-<round>.json` come from `workload.py` (NYC taxi trips, Bluesky, tweets).

```
python3 scripts/cmp.py tuned module tuned builtin
python3 scripts/cmp_workload.py tuned module tuned builtin
python3 scripts/four.py loadable
```
