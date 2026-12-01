#!/usr/bin/env python3
"""Side-by-side summary of bench.py results. cmp.py DIR side1 side2 ...  (reads DIR/b-<side>-*.json; the first side is the baseline)"""
import glob, json, os, statistics, sys

d, S = sys.argv[1], sys.argv[2:]
med = statistics.median
B = {s: [json.load(open(p)) for p in sorted(glob.glob(os.path.join(d, "b-%s-*.json" % s)))] for s in S}
print("rounds:", {s: len(B[s]) for s in S}, "operations answered with errors:", {s: len({o["op"] for r in B[s] for o in r["ops"] if o.get("errors", 0)}) for s in S})
idx = {s: {o["op"]: i for i, o in enumerate(B[s][0]["ops"])} for s in S}
def t(s, op):
    # A build that answers an operation with errors does not support it: leave it out for that build.
    rows = [r["ops"][idx[s][op]] for r in B[s]]
    return None if any(o.get("errors", 0) for o in rows) else med([o["usec_per_call"] for o in rows])
ops = [o["op"] for o in B[S[0]][0]["ops"] if all(o["op"] in idx[s] for s in S)]
jops = [op for op in ops if B[S[0]][0]["ops"][idx[S[0]][op]]["cmd"].upper().startswith("JSON")]
print("| Operation | " + " | ".join(S) + " | " + " | ".join("%s speed-up" % s for s in S[1:]) + " |")
print("|---|" + "---:|" * (2 * len(S) - 1))
R = {s: [] for s in S[1:]}
for op in ops:
    v = [t(s, op) for s in S]
    if v[0] is None:
        continue
    if op in jops:
        for s, x in zip(S[1:], v[1:]):
            if x is not None:
                R[s].append(v[0] / x)
    print("| %s | %s | %s |" % (op, " | ".join("n/a" if x is None else "%.2f" % x for x in v),
                                " | ".join("n/a" if x is None else "%.2fx" % (v[0] / x) for x in v[1:])))
for s in S[1:]:
    r = R[s]
    print("%-10s vs %s: median %.2fx  geomean %.2fx  min %.2fx  max %.2fx  faster on %d of %d" % (
        s, S[0], med(r), statistics.geometric_mean(r), min(r), max(r), sum(x > 1 for x in r), len(r)))
print("\nmemory (bytes per key):")
for i, m in enumerate(B[S[0]][0]["memory"]):
    f = "used_memory_per_key" if m["docs"] >= 1000 and m["text_bytes_avg"] < 4096 else "memory_usage_avg"
    print("  %-14s %s" % (m["shape"], "  ".join("%10d" % med([r["memory"][i][f] for r in B[s]]) for s in S)))
for k in ("save_sec", "load_sec", "flushall_sync_sec"):
    if all(k in r["persist"] for s in S for r in B[s]):
        print("  %-18s %s" % (k, "  ".join("%8.3f" % med([r["persist"][k] for r in B[s]]) for s in S)))
