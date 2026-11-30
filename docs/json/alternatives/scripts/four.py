#!/usr/bin/env python3
"""Four-way summary: valkey-json, the C engine as a loadable module (plain and -Bsymbolic), built-in.
   four.py DIR   (reads DIR/b-<side>-N.json from bench.py and DIR/w-<side>-N.json from workload.py)"""
import glob, json, os, statistics, sys

d = sys.argv[1]
S = ["module", "so", "sosym", "builtin"]
med = statistics.median
gm = lambda v: statistics.geometric_mean(v)

B = {s: [json.load(open(p)) for p in sorted(glob.glob(os.path.join(d, "b-%s-*.json" % s)))] for s in S}
print("bench.py rounds:", {s: len(B[s]) for s in S})
ops = [o["op"] for o in B["module"][0]["ops"]]
idx = {s: {o["op"]: i for i, o in enumerate(B[s][0]["ops"])} for s in S}
t = lambda s, op: med([r["ops"][idx[s][op]]["usec_per_call"] for r in B[s]])
errs = sum(o.get("errors", 0) for s in S for r in B[s] for o in r["ops"])
print("errors:", errs)
json_ops = [op for op in ops if all(op in idx[s] for s in S) and B["module"][0]["ops"][idx["module"][op]]["cmd"].upper().startswith("JSON")]
core_ops = [op for op in ops if op not in json_ops and all(op in idx[s] for s in S)]
print("JSON ops:", len(json_ops), "core ops:", len(core_ops))
rows = []
for op in json_ops:
    m, so, sy, b = (t(s, op) for s in S)
    rows.append((op, m, so, sy, b))
for name, k in (("so", 2), ("sosym", 3), ("builtin", 4)):
    r = [x[1] / x[k] for x in rows]
    print("%-8s vs valkey-json: median %.2fx  geomean(cap 10) %.2fx  min %.2fx  faster on %d of %d" % (
        name, med(r), gm([min(v, 10) for v in r]), min(r), sum(v > 1 for v in r), len(r)))
for name, k in (("so", 2), ("sosym", 3)):
    r = [x[k] / x[4] for x in rows]
    print("%-8s time / built-in time: median %.3f  geomean %.3f  min %.3f  max %.3f  within 5%%: %d of %d" % (
        name, med(r), gm(r), min(r), max(r), sum(0.95 <= v <= 1.05 for v in r), len(r)))
print("\n| Operation | valkey-json | C engine, loadable | loadable, -Bsymbolic | Built-in | loadable / built-in |")
print("|---|---:|---:|---:|---:|---:|")
for op, m, so, sy, b in rows:
    print("| %s | %.2f | %.2f | %.2f | %.2f | %.2f |" % (op, m, so, sy, b, so / b))
print("\ncore ops (us):")
for op in core_ops:
    print("  %-40s %s" % (op, "  ".join("%.2f" % t(s, op) for s in S)))
print("\nmemory:")
for i, m in enumerate(B["module"][0]["memory"]):
    f = "used_memory_per_key" if m["docs"] >= 1000 and m["text_bytes_avg"] < 4096 else "memory_usage_avg"
    print("  %-40s %s" % (m["shape"], "  ".join("%d" % med([r["memory"][i][f] for r in B[s]]) for s in S)))
for k in ("save_sec", "load_sec", "flushall_sync_sec"):
    print("  %-30s %s" % (k, "  ".join("%.3f" % med([r["persist"][k] for r in B[s]]) for s in S)))

W = {s: [json.load(open(p)) for p in sorted(glob.glob(os.path.join(d, "w-%s-*.json" % s)))] for s in S}
if all(W.values()):
    print("\nworkload.py rounds:", {s: len(W[s]) for s in S})
    names = [x["dataset"] for x in W["module"][0]["datasets"]]
    g = lambda s, ds, f: med([f(next(x for x in r["datasets"] if x["dataset"] == ds)) for r in W[s]])
    wr = []
    for ds in names:
        print("%s: mem/key %s | SET us %s | SAVE s %s | reload s %s | mismatches %d" % (
            ds, " ".join("%d" % g(s, ds, lambda x: x["memory_per_key"]) for s in S),
            " ".join("%.2f" % g(s, ds, lambda x: x["load_set_usec"]) for s in S),
            " ".join("%.2f" % g(s, ds, lambda x: x["save_seconds"]) for s in S),
            " ".join("%.2f" % g(s, ds, lambda x: x["load_rdb_seconds"]) for s in S),
            sum(x["roundtrip_mismatches"] for s in S for r in W[s] for x in r["datasets"] if x["dataset"] == ds)))
        for op in [o["op"] for o in next(x for x in W["module"][0]["datasets"] if x["dataset"] == ds)["ops"]]:
            f = lambda x: next(o for o in x["ops"] if o["op"] == op)["usec_per_call"]
            v = [g(s, ds, f) for s in S]
            wr.append(v)
            print("    %-36s %s   so/builtin %.2f" % (op, "  ".join("%7.2f" % x for x in v), v[1] / v[3]))
        for tp in next(x for x in W["module"][0]["datasets"] if x["dataset"] == ds)["throughput"]:
            f = lambda x: next(o for o in x["throughput"] if o["op"] == tp["op"])["rps"]
            v = [g(s, ds, f) for s in S]
            print("    50 clients %-46s %s   so/builtin %.2f" % (tp["op"], "  ".join("%8.0f" % x for x in v), v[1] / v[3]))
    for name, k in (("so", 1), ("sosym", 2), ("builtin", 3)):
        r = [v[0] / v[k] for v in wr]
        print("workload %-8s vs valkey-json: median %.2fx min %.2fx max %.2fx (%d ops)" % (name, med(r), min(r), max(r), len(r)))
    r = [v[1] / v[3] for v in wr]
    print("workload so time / built-in time: median %.3f min %.3f max %.3f" % (med(r), min(r), max(r)))
