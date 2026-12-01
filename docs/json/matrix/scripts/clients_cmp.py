#!/usr/bin/env python3
"""Summarise clients.py results. clients_cmp.py DIR side...   (reads DIR/c-<side>-*.json; first side is the baseline)"""
import glob, json, os, statistics as st, sys

d, S = sys.argv[1], sys.argv[2:]
R = {s: [json.load(open(p)) for p in sorted(glob.glob(os.path.join(d, "c-%s-*.json" % s)))] for s in S}
print("rounds:", {s: len(R[s]) for s in S}, " command errors:", {s: sum(len(r.get("errorstats", {})) for r in R[s]) for s in S})
def med(s, w, p, f):
    v = [next(x for x in r["rows"] if x["workload"] == w and x["pipeline"] == p)[f] for r in R[s]]
    return None if any(x is None for x in v) else st.median(v)
def spread(s, w, p):
    v = [next(x for x in r["rows"] if x["workload"] == w and x["pipeline"] == p)["rps"] for r in R[s]]
    return 0 if any(x is None for x in v) else 100 * (max(v) - min(v)) / st.median(v)
W = []
for x in R[S[0]][0]["rows"]:
    if x["workload"] not in W:
        W.append(x["workload"])
for p in (16, 1):
    print("\n### 50 connections, pipeline %d" % p)
    print("| Workload | " + " | ".join("%s req/s" % s for s in S) + " | " + " | ".join("%s ratio" % s for s in S[1:]) + " | p99 ms: " + " / ".join(S) + " |")
    print("|---|" + "---:|" * (2 * len(S)))
    ratios = {s: [] for s in S[1:]}
    worst = 0
    for w in W:
        v = [med(s, w, p, "rps") for s in S]
        worst = max([worst] + [spread(s, w, p) for s in S])
        if not w.startswith("string"):
            for s, x in zip(S[1:], v[1:]):
                if x is not None:
                    ratios[s].append(x / v[0])
        fmt = lambda x, f: "n/a" if x is None else f(x)
        print("| %s | %s | %s | %s |" % (w, " | ".join(fmt(x, lambda y: format(round(y), ",")) for x in v),
                                       " | ".join(fmt(x, lambda y: "%.2fx" % (y / v[0])) for x in v[1:]),
                                       " / ".join(fmt(med(s, w, p, "p99_ms"), lambda y: "%.2f" % y) for s in S)))
    for s in S[1:]:
        r = ratios[s]
        print("%s over %s, %d JSON workloads at pipeline %d: median %.2fx  min %.2fx  max %.2fx" % (s, S[0], len(r), p, st.median(r), min(r), max(r)))
    print("largest spread between rounds: %.0f%%" % worst)
