#!/usr/bin/env python3
"""Summarise profcmp.py output: per operation and side, the mean over rounds.

  python3 profsum.py .        # tables
  python3 profsum.py . -v     # and cycles per call by symbol
"""
import glob, os, re, sys, statistics as st
D = sys.argv[1]
OPS = ["incr-score", "incr-ints", "get-order", "set-age", "get-records", "set-emb-short", "get-emb-short", "incr-age", "get-profile", "set-profile"]
SIDES = ["builtin", "cso", "rust", "rustv82"]
MODDSO = {"cso": "libjson-fd.so", "rust": "libvalkey_json_rs_v3_final.so", "rustv82": "libvalkey_json_rs_v3_v82.so"}


def parse(f):
    t = open(f).read()
    r = {}
    m = re.findall(r"usec_per_call ([0-9.]+)\s+calls (\d+)", t)
    r["us_stat"], r["us_rec"] = float(m[0][0]), float(m[1][0])
    for name, v in re.findall(r"^\s+(\S+:u)\s+([0-9.nan]+) per call", t, re.M):
        r[name.split(":")[0]] = float(v)
    dso = t.split("-- by dso\n")[1].split("-- by dso,sym")[0]
    r["dso"] = {n: float(p) for p, n in re.findall(r"([0-9.]+)%\s+(\S+)", dso)}
    syms = t.split("-- by dso,sym\n")[1]
    r["sym"] = [(float(p), d, s.strip()) for p, d, s in re.findall(r"([0-9.]+)%\s+(\S+)\s+\[\.\]\s+(.*)", syms)]
    return r


def mean(xs):
    xs = [x for x in xs if x == x]
    return st.mean(xs) if xs else float("nan")


res = {}
for op in OPS:
    for s in SIDES:
        fs = sorted(glob.glob(os.path.join(D, "r*", "%s-%s.txt" % (op, s))))
        if fs:
            res[op, s] = [parse(f) for f in fs]


def g(op, s, k):
    return mean([r.get(k, float("nan")) for r in res.get((op, s), [])])


def share(op, s, dso):
    return mean([r["dso"].get(dso, 0.0) for r in res.get((op, s), [])]) / 100


print("Time per call (us, commandstats, mean of rounds and windows), and counters per call over the whole server process")
print("| Operation | built-in | C as module | Rust | Rust / C module | instr C | instr Rust | instr ratio | cycles C | cycles Rust | IPC C | IPC Rust |")
print("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
for op in OPS:
    us = {s: mean([g(op, s, "us_stat"), g(op, s, "us_rec")]) for s in SIDES}
    ic, ir = g(op, "cso", "instructions"), g(op, "rust", "instructions")
    cc, cr = g(op, "cso", "cycles"), g(op, "rust", "cycles")
    print("| %s | %.2f | %.2f | %.2f | %.2f | %.0f | %.0f | %.2f | %.0f | %.0f | %.2f | %.2f |" % (op, us["builtin"], us["cso"], us["rust"], us["rust"] / us["cso"], ic, ir, ir / ic, cc, cr, ic / cc, ir / cr))
print()
print("Cycles per call by library (whole-process cycles x sample share)")
print("| Operation | server C | server Rust | JSON code C | JSON code Rust | JSON ratio | libc C | libc Rust |")
print("|---|---:|---:|---:|---:|---:|---:|---:|")
for op in OPS:
    row = [op]
    vals = {}
    for s in ("cso", "rust"):
        cyc = g(op, s, "cycles")
        vals[s] = {k: cyc * share(op, s, d) for k, d in (("srv", "valkey-server"), ("mod", MODDSO[s]), ("libc", "libc.so.6"))}
    print("| %s | %.0f | %.0f | %.0f | %.0f | %.2f | %.0f | %.0f |" % (op, vals["cso"]["srv"], vals["rust"]["srv"], vals["cso"]["mod"], vals["rust"]["mod"], vals["rust"]["mod"] / vals["cso"]["mod"], vals["cso"]["libc"], vals["rust"]["libc"]))
print()
print("Other counters per call: branch mispredicts, L1D refills, L1I refills, frontend stall cycles, backend stall cycles")
print("| Operation | brmiss C | brmiss Rust | L1D C | L1D Rust | L1I C | L1I Rust | FE stall C | FE stall Rust | BE stall C | BE stall Rust |")
print("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
for op in OPS:
    r = [g(op, s, k) for k in ("br_mis_pred_retired", "l1d_cache_refill", "l1i_cache_refill", "stall_frontend", "stall_backend") for s in ("cso", "rust")]
    print("| %s | " % op + " | ".join("%.0f" % x for x in r) + " |")
print()
print("Rust built for armv8.2-a like the C code")
print("| Operation | C module (us) | Rust default (us) | Rust armv8.2-a (us) | default / C | armv8.2-a / C | instr default | instr armv8.2-a |")
print("|---|---:|---:|---:|---:|---:|---:|---:|")
for op in OPS:
    us = {s: mean([g(op, s, "us_stat"), g(op, s, "us_rec")]) for s in SIDES}
    print("| %s | %.2f | %.2f | %.2f | %.2f | %.2f | %.0f | %.0f |" % (op, us["cso"], us["rust"], us["rustv82"], us["rust"] / us["cso"], us["rustv82"] / us["cso"], g(op, "rust", "instructions"), g(op, "rustv82", "instructions")))
print()
print("Where the extra cycles of the Rust module go: its own code, the allocator (je_* symbols), and everything else")
print("| Operation | extra cycles per call | in the Rust code | in the allocator | elsewhere |")
print("|---|---:|---:|---:|---:|")


def symcyc(op, s, pred):
    return mean([sum(p for p, d, sym in r["sym"] if pred(d, sym)) for r in res[op, s]]) * g(op, s, "cycles") / 100


for op in OPS:
    tot = g(op, "rust", "cycles") - g(op, "cso", "cycles")
    js = g(op, "rust", "cycles") * share(op, "rust", MODDSO["rust"]) - g(op, "cso", "cycles") * share(op, "cso", MODDSO["cso"])
    al = symcyc(op, "rust", lambda d, s: s.startswith("je_")) - symcyc(op, "cso", lambda d, s: s.startswith("je_"))
    print("| %s | %.0f | %.0f%% | %.0f%% | %.0f%% |" % (op, tot, 100 * js / tot, 100 * al / tot, 100 * (tot - js - al) / tot))
if "-v" in sys.argv:
    for op in OPS:
        print("\n==== %s" % op)
        for s in ("cso", "rust", "rustv82"):
            rs = res.get((op, s), [])
            if not rs: continue
            cyc = g(op, s, "cycles")
            agg = {}
            for r in rs:
                for p, d, sym in r["sym"]:
                    agg[(d, sym[:70])] = agg.get((d, sym[:70]), 0) + p / len(rs)
            print("-- %s (cycles per call by symbol)" % s)
            for (d, sym), p in sorted(agg.items(), key=lambda x: -x[1])[:22]:
                print("   %6.0f  %-14s %s" % (cyc * p / 100, d[:14], sym))
