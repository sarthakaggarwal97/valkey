#!/usr/bin/env python3
"""Summarise bench_v2 results (18 public JSON files). v2cmp.py DIR label...   (reads DIR/v2-<label>.r*.json)
The first label is the baseline for speed-ups; memory is MEMORY USAGE of one key."""
import glob, json, os, statistics as st, sys

d, L = sys.argv[1], sys.argv[2:]

def load(label):
    ops, mem = {}, {}
    files = sorted(glob.glob(os.path.join(d, "v2-%s.r*.json" % label)))
    for p in files:
        for name, ds in json.load(open(p))["datasets"].items():
            mem.setdefault(name, []).append(ds["mem"]["memory_usage_1"])
            for op, x in ds["ops"].items():
                u = x if isinstance(x, (int, float)) else x.get("usec", x.get("usec_per_call"))
                if isinstance(u, list):
                    u = st.median(u)
                if u is not None:
                    ops.setdefault((name, op), []).append(u)
    return {k: st.median(v) for k, v in ops.items()}, {k: st.median(v) for k, v in mem.items()}, len(files)

D = {l: load(l) for l in L}
base = L[0]
B, Bm, _ = D[base]
print("rounds:", {l: D[l][2] for l in L})
print("| Build | Median speed-up over %s | Faster / slower | Recursive reads, median | Memory against %s, median over files |" % (base, base))
print("|---|---:|---:|---:|---:|")
for l in L:
    O, M, _ = D[l]
    keys = [k for k in B if k in O and O[k] > 0 and B[k] > 0]
    r = [B[k] / O[k] for k in keys]
    rd = [B[k] / O[k] for k in keys if ".." in k[1]]
    m = [M[x] / Bm[x] for x in Bm if x in M]
    print("| %s | %.2fx | %d / %d of %d | %.2fx (%d ops) | %.0f%% |" % (
        l, st.median(r), sum(x > 1 for x in r), sum(x < 1 for x in r), len(r), st.median(rd), len(rd), 100 * st.median(m)))
for l in L[1:]:
    for o in L[1:]:
        if l < o:
            A, C = D[l][0], D[o][0]
            r = [C[k] / A[k] for k in A if k in C and A[k] > 0 and C[k] > 0]
            print("%s against %s: median %.3fx of its speed (%d ops)" % (l, o, st.median(r), len(r)))
print("\nmemory of one key (bytes):")
for name in ("twitter", "canada", "citm_catalog"):
    print("  %-13s %s" % (name, "  ".join("%s %d" % (l, D[l][1][name]) for l in L)))
