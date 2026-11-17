# Smoke: c-builtin (original) vs c-fast (json-builtin-fast-descent)

old server: /local/home/sarthagg/.kiro/crew/workspace/valkey-json-build/valkey-json-builtin/src/valkey-server
new server: /local/home/sarthagg/.kiro/crew/workspace/valkey-json-build/valkey-json-builtin-fast/src/valkey-server
seed: 7

datasets: 18

## Per-file bench ops and extra descent cases
apache_builds          127275 bytes    963 commands  ok
canada                 2251051 bytes    963 commands  ok
citm_catalog           1727204 bytes    963 commands  ok
github_events           65132 bytes    823 commands  ok
gsoc-2018              3327831 bytes    756 commands  ok
instruments            220346 bytes    963 commands  ok
marine_ik              2983466 bytes    963 commands  ok
mesh                   723597 bytes    959 commands  ok
numbers                150124 bytes    332 commands  ok
random                 510476 bytes    963 commands  ok
store                    1895 bytes    865 commands  ok
truenull                12000 bytes    330 commands  ok
twitter                631515 bytes    963 commands  ok
twitterescaped         562408 bytes    963 commands  ok
update-center          533178 bytes    961 commands  ok
webxml                   3468 bytes    739 commands  ok
wikipedia                 432 bytes    963 commands  ok
wikipedia_compact         309 bytes    963 commands  ok

## Scalar roots, deep documents, removed members
special cases: 2092 commands  ok

## Random documents and paths
random[default caps]: 300 docs, 16200 commands  ok
random[small caps (spine form)]: 300 docs, 16200 commands  ok

## Datasets again with small caps (spine form)
apache_builds            272 commands  ok
canada                   272 commands  ok
citm_catalog             272 commands  ok
github_events            232 commands  ok
gsoc-2018                216 commands  ok
instruments              272 commands  ok
marine_ik                272 commands  ok
mesh                     272 commands  ok
numbers                   94 commands  ok
random                   272 commands  ok
store                    244 commands  ok
truenull                  94 commands  ok
twitter                  272 commands  ok
twitterescaped           272 commands  ok
update-center            272 commands  ok
webxml                   208 commands  ok
wikipedia                272 commands  ok
wikipedia_compact        272 commands  ok

SMOKE PASSED: 54239 commands, every reply equal.

## rust-v3 probe and fuzz set (tools/diff_probe.py, tools/fuzz.py 3 400), original vs new

- diff_probe.py: read cases 286, diffs 0. write cases 88, diffs 0.
- fuzz.py seed 3, 400 ops per file on 12 files: bad 0, final documents and memory equal, reload equal.

## Other checks

- `make -C src/modules/json/tests/path test` and `asan`: 0 failures (includes the golden corpus and the depth-limit cases).
- `make CC=gcc -C src/modules/json/tests/engine check-quick`: 325620 steps, 0 failures.
- JSON Tcl files (tests/unit/type/json*.tcl, unit/cluster/json*, integration/json*) run on the original and the new server with tclsh 8.5: 934 ok on each, the same failures on each (Tcl 8.5 lacks `lsort -stride`, `try`, `entier`; two STRAPPEND and one NUMINCRBY test fail on the original too).
