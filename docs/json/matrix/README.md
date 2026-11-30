# Every approach on both harnesses and both architectures: raw results

Data for section 3.15 of [RESULTS.md](../RESULTS.md). Three interleaved rounds per build, and every module loaded into a server built without JSON from the same source as the built-in.

| Directory | What it holds |
|---|---|
| `graviton-public-files/` | Harness 2 (18 public files, 531 operations) on Graviton: `cpp-base` (valkey-json), `cpp-tuned`, `engine-so-sym` (the engine as a loadable module), `builtin`, `fast` (built-in with the descent walker). |
| `x86-same-source/` | x86-64. `v2-*` files are harness 2 with the same builds plus `engine-so` (plain link) and `rust-v3` (the Rust port). `b-*` files are harness 1 (69 synthetic operations): `module`, `tuned`, `sosym`, `builtin`, `fast`. |
| `graviton-clients/` | 50 connections from `valkey-benchmark`, pipeline 16 and 1: `module`, `tuned`, `builtin`. |
| `scripts/` | The summary scripts, and `clients.py`, which produced the client-side run. |

File paths inside the x86-64 results are shortened to `<workspace>/...`.

```
python3 scripts/v2cmp.py graviton-public-files cpp-base cpp-tuned engine-so-sym builtin fast
python3 scripts/v2cmp.py x86-same-source cpp-base cpp-tuned engine-so engine-so-sym rust-v3 builtin fast
python3 scripts/cmp.py x86-same-source module tuned sosym builtin fast
python3 scripts/clients_cmp.py graviton-clients module tuned builtin
```
