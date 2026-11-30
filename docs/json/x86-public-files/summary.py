#!/usr/bin/env python3
"""Recompute the headline figures of the x86-64 public-files run from its result files.
   summary.py   (run in this directory)"""
import glob, json, statistics as st

def load(pat):
    runs = [json.load(open(p)) for p in sorted(glob.glob(pat))]
    ops, mem = {}, {}
    for r in runs:
        for name, d in r["datasets"].items():
            mem.setdefault(name, []).append(d["mem"]["memory_usage_1"])
            for op, x in d["ops"].items():
                u = x if isinstance(x, (int, float)) else x.get("usec", x.get("usec_per_call"))
                if isinstance(u, list):
                    u = st.median(u)
                if u is not None:
                    ops.setdefault((name, op), []).append(u)
    return {k: st.median(v) for k, v in ops.items()}, {k: st.median(v) for k, v in mem.items()}, runs

def speed(of, against, sel=None):
    """Median of against-time / of-time: above 1 means `of` is faster."""
    r = [against[k] / of[k] for k in of if k in against and of[k] > 0 and against[k] > 0 and (sel is None or sel(k))]
    return "median %.2fx over %d ops, faster on %d, slower on %d" % (st.median(r), len(r), sum(x > 1 for x in r), sum(x < 1 for x in r))

B, Bm, _ = load("stock-tuned-builtin/c-builtin.r*.json")
S, Sm, _ = load("stock-tuned-builtin/cpp-base.r*.json")
T, Tm, _ = load("stock-tuned-builtin/cpp-tuned.r*.json")
print("built-in against stock valkey-json:", speed(B, S))
print("tuned valkey-json against stock:   ", speed(T, S))
print("tuned valkey-json against built-in:", speed(T, B))
B2, _, _ = load("same-server/c-builtin-head.r*.json")
S2, _, _ = load("same-server/cpp-base-jemalloc.r*.json")
T2, _, _ = load("same-server/cpp-tuned-jemalloc.r*.json")
print("same jemalloc server, 6 files: built-in against stock:", speed(B2, S2))
print("same jemalloc server, 6 files: tuned against built-in:", speed(T2, B2))
C, Cm, _ = load("rust-and-fast-descent/c-builtin.json")
F, _, _ = load("rust-and-fast-descent/c-fast.json")
R3, R3m, _ = load("rust-and-fast-descent/rust-v3.json")
R2, R2m, _ = load("rust-and-fast-descent/rust-v2.json")
print("Rust port of the built-in's design against built-in:", speed(R3, C))
print("earlier Rust module against built-in:               ", speed(R2, C))
print("fast descent against built-in, all ops:      ", speed(F, C))
print("fast descent against built-in, recursive ops:", speed(F, C, lambda k: ".." in k[1]))
r = sorted(Bm[d] / Sm[d] for d in Bm)
print("memory, built-in / stock over %d files: median %.2f, %.2f to %.2f" % (len(r), st.median(r), r[0], r[-1]))
print("memory, tuned / stock: largest difference %.1f%%" % (100 * max(abs(Tm[d] / Sm[d] - 1) for d in Sm)))
for d in ("twitter", "canada", "citm_catalog"):
    print("  %-13s stock %d  tuned %d  built-in %d  Rust port %d" % (d, Sm[d], Tm[d], Bm[d], R3m[d]))
