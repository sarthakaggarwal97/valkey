#!/usr/bin/env python3
"""Tuned Rust module against the module as first measured, the C built-in and valkey-json.

  rustcmp.py RESULTS_DIR"""
import glob, json, os, statistics as st, sys

D = sys.argv[1]


def ops(tag):
    rs = [json.load(open(f)) for f in sorted(glob.glob(os.path.join(D, "b-%s-*.json" % tag)))]
    assert len(rs) == 3, tag
    d = {}
    for r in rs:
        for o in r["ops"]:
            if not (o.get("errors") or o.get("failed")):
                d.setdefault(o["op"], []).append(o["usec_per_call"])
    return {k: st.median(v) for k, v in d.items() if len(v) == 3}, rs


M, _ = ops("module")
C, rc = ops("fast")
R0, r0 = ops("rust3")
R1, r1 = ops("rust3tuned")
names = [n for n in C if not n.startswith("core") and n in R0 and n in R1]
FIVE = ["set profile (replace)", "get profile", "get $.address.city", "set $.address.city (nested)", "numincrby $.age 1"]
print("%d operations all four implement" % len(names))
print("%-32s %9s %9s %9s %9s   %s" % ("operation (us)", "valkey-json", "C", "rust", "tuned", "rust/C  tuned/C"))
SHOW = FIVE + ["set $.address (object)", "add member $.extra", "ints100k: get $[n]", "records: get $[50000].name", "emb_full: get", "str10k: set", "ints100k: set",
               "records: set whole", "records: get whole", "records: get $[*].id", "numincrby $.score 0.25"]
for n in SHOW:
    print("%-32s %9.2f %9.2f %9.2f %9.2f   %.2f    %.2f" % (n[:32], M[n], C[n], R0[n], R1[n], R0[n] / C[n], R1[n] / C[n]))


def rng(a, b, ns):
    r = sorted(a[n] / b[n] for n in ns)
    return "min %.2f  median %.2f  max %.2f" % (r[0], st.median(r), r[-1])


print("\nfive operations, rust/C:  ", rng(R0, C, FIVE))
print("five operations, tuned/C: ", rng(R1, C, FIVE))
print("all %d, rust/C:           " % len(names), rng(R0, C, names))
print("all %d, tuned/C:          " % len(names), rng(R1, C, names))
print("tuned within 10%% of C or faster: %d of %d (before tuning %d)" % (sum(R1[n] <= 1.10 * C[n] for n in names), len(names), sum(R0[n] <= 1.10 * C[n] for n in names)))
print("tuned faster than C: %d of %d (before tuning %d)" % (sum(R1[n] < C[n] for n in names), len(names), sum(R0[n] < C[n] for n in names)))
print("median speed-up over valkey-json: C %.2fx  rust %.2fx  tuned %.2fx (over the %d)" % (st.median(M[n] / C[n] for n in names), st.median(M[n] / R0[n] for n in names), st.median(M[n] / R1[n] for n in names), len(names)))
worst = sorted(names, key=lambda n: -R1[n] / C[n])[:8]
print("largest tuned/C:", ", ".join("%s %.2f" % (n, R1[n] / C[n]) for n in worst))
mem = lambda rs: {m["shape"]: st.median(x["used_memory_per_key"] for r in rs for x in r["memory"] if x["shape"] == m["shape"]) for m in rs[0]["memory"]}
mc, m0, m1 = mem(rc), mem(r0), mem(r1)
print("memory per key, tuned against before:", ", ".join("%s %.0f/%.0f" % (s, m1[s], m0[s]) for s in mc))
print("memory per key, tuned as %% of C:", ", ".join("%s %.0f%%" % (s, 100 * m1[s] / mc[s]) for s in mc))
