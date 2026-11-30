#!/usr/bin/env python3
"""Summarise workload.py results: medians over rounds, valkey-json against built-in.

  report_workload.py DIR    (reads DIR/module-*.json and DIR/builtin-*.json)"""
import glob, json, os, statistics, sys

d = sys.argv[1]
runs = {side: [json.load(open(p)) for p in sorted(glob.glob(os.path.join(d, side + "-*.json")))]
        for side in ("module", "builtin")}


def med(side, ds, f):
    vals = [f(next(x for x in r["datasets"] if x["dataset"] == ds)) for r in runs[side]]
    vals = [v for v in vals if v is not None]
    return statistics.median(vals) if vals else None


def spread(side, ds, f):
    vals = [f(next(x for x in r["datasets"] if x["dataset"] == ds)) for r in runs[side]]
    return (max(vals) - min(vals)) / statistics.median(vals) if vals and statistics.median(vals) else 0


names = [x["dataset"] for x in runs["module"][0]["datasets"]]
print("Rounds: %d per side.\n" % len(runs["module"]))
print("| Dataset | Keys | JSON text per doc | valkey-json per key | Built-in per key | Ratio | JSON.SET µs, valkey-json and built-in | SAVE s | Reload s | Read back equal |")
print("|---|---:|---:|---:|---:|---:|---:|---:|---:|---|")
for ds in names:
    one = lambda side: next(x for x in runs[side][0]["datasets"] if x["dataset"] == ds)
    mm, bm = med("module", ds, lambda x: x["memory_per_key"]), med("builtin", ds, lambda x: x["memory_per_key"])
    ms, bs = med("module", ds, lambda x: x["load_set_usec"]), med("builtin", ds, lambda x: x["load_set_usec"])
    rt = all(x["roundtrip_mismatches"] == 0 for side in runs for r in runs[side] for x in r["datasets"]
             if x["dataset"] == ds)
    print("| %s | %s | %s B | %s B | %s B | %d%% | %.2f and %.2f | %.2f and %.2f | %.2f and %.2f | %s |" % (
        ds, format(one("module")["keys"], ","), format(round(one("module")["text_bytes_per_doc"]), ","),
        format(round(mm), ","), format(round(bm), ","), round(100 * bm / mm), ms, bs,
        med("module", ds, lambda x: x["save_seconds"]), med("builtin", ds, lambda x: x["save_seconds"]),
        med("module", ds, lambda x: x["load_rdb_seconds"]), med("builtin", ds, lambda x: x["load_rdb_seconds"]),
        "yes" if rt else "NO"))

print("\n| Dataset | Operation | valkey-json µs | Built-in µs | Speed-up | Spread, valkey-json and built-in |")
print("|---|---|---:|---:|---:|---:|")
ratios = []
for ds in names:
    ops = [o["op"] for o in next(x for x in runs["module"][0]["datasets"] if x["dataset"] == ds)["ops"]]
    for op in ops:
        f = lambda x: next(o for o in x["ops"] if o["op"] == op)["usec_per_call"]
        m, b = med("module", ds, f), med("builtin", ds, f)
        ratios.append(m / b)
        print("| %s | %s | %.2f | %.2f | %.2f× | %.0f%% and %.0f%% |" % (
            ds, op, m, b, m / b, 100 * spread("module", ds, f), 100 * spread("builtin", ds, f)))
print("\nOperations: %d. Median speed-up %.2f×, smallest %.2f×, largest %.2f×." % (
    len(ratios), statistics.median(ratios), min(ratios), max(ratios)))

print("\n| Dataset | Command, 50 clients, pipeline 16 | valkey-json req/s | Built-in req/s | Ratio |")
print("|---|---|---:|---:|---:|")
for ds in names:
    for t in next(x for x in runs["module"][0]["datasets"] if x["dataset"] == ds)["throughput"]:
        f = lambda x: next(o for o in x["throughput"] if o["op"] == t["op"])["rps"]
        m, b = med("module", ds, f), med("builtin", ds, f)
        print("| %s | `%s` | %s | %s | %.2f× |" % (ds, t["op"], format(round(m), ","), format(round(b), ","), b / m))
