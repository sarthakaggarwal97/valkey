#!/usr/bin/env python3
"""Side-by-side summary of workload.py results. cmp_workload.py DIR side1 side2 ...  (reads DIR/w-<side>-*.json; first side is the baseline)"""
import glob, json, os, statistics, sys

d, S = sys.argv[1], sys.argv[2:]
med = statistics.median
W = {s: [json.load(open(p)) for p in sorted(glob.glob(os.path.join(d, "w-%s-*.json" % s)))] for s in S}
print("rounds:", {s: len(W[s]) for s in S})
names = [x["dataset"] for x in W[S[0]][0]["datasets"]]
g = lambda s, ds, f: med([f(next(x for x in r["datasets"] if x["dataset"] == ds)) for r in W[s]])
R = {s: [] for s in S[1:]}
print("| Dataset | Measure | " + " | ".join(S) + " |")
print("|---|---|" + "---:|" * len(S))
for ds in names:
    mm = sum(x["roundtrip_mismatches"] for s in S for r in W[s] for x in r["datasets"] if x["dataset"] == ds)
    for label, f, fmt in (("memory per key (bytes)", lambda x: x["memory_per_key"], "%d"), ("JSON.SET µs", lambda x: x["load_set_usec"], "%.2f"),
                          ("SAVE s", lambda x: x["save_seconds"], "%.2f"), ("reload s", lambda x: x["load_rdb_seconds"], "%.2f")):
        print("| %s | %s | %s |" % (ds, label, " | ".join(fmt % g(s, ds, f) for s in S)))
    for op in [o["op"] for o in next(x for x in W[S[0]][0]["datasets"] if x["dataset"] == ds)["ops"]]:
        f = lambda x: next(o for o in x["ops"] if o["op"] == op)["usec_per_call"]
        v = [g(s, ds, f) for s in S]
        for s, x in zip(S[1:], v[1:]):
            R[s].append(v[0] / x)
        print("| %s | %s µs | %s |" % (ds, op, " | ".join("%.2f" % x for x in v)))
    for tp in next(x for x in W[S[0]][0]["datasets"] if x["dataset"] == ds)["throughput"]:
        f = lambda x: next(o for o in x["throughput"] if o["op"] == tp["op"])["rps"]
        print("| %s | 50 clients `%s` req/s | %s |" % (ds, tp["op"], " | ".join("%d" % g(s, ds, f) for s in S)))
    print("| %s | read-back mismatches (all sides) | %d |" % (ds, mm))
for s in S[1:]:
    r = R[s]
    print("%-8s vs %s: median %.2fx  min %.2fx  max %.2fx  (%d ops)" % (s, S[0], med(r), min(r), max(r), len(r)))
