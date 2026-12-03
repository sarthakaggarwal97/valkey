#!/usr/bin/env python3
"""Profile one JSON command on a private server: perf stat counters per call, then
perf record by library and symbol. Same server pinning and documents as bench.py.

  profcmp.py --server BIN [--module SO] --op NAME --tag TAG --out DIR [--secs 6]
"""
import argparse, os, random, subprocess, sys, threading, time
sys.path.insert(0, "/dev/shm/json-bench/bench")
import bench

K = 20000
EVENTS = ["instructions:u", "cycles:u", "br_mis_pred_retired:u", "l1d_cache_refill:u", "l1i_cache_refill:u",
          "stall_frontend:u", "stall_backend:u", "stall_backend_mem:u"]


def key(p, r):
    return "%s:%d" % (p, r.randrange(K))


# name -> (shapes to load, stat command, pipeline depth, generator(i, rnd) -> command tuple)
OPS = {
    "incr-score": (["profile"], "JSON.NUMINCRBY", 100, lambda d, i, r: ("JSON.NUMINCRBY", key("p", r), "$.score", "0.25" if i % 2 == 0 else "-0.25")),
    "incr-age": (["profile"], "JSON.NUMINCRBY", 100, lambda d, i, r: ("JSON.NUMINCRBY", key("p", r), "$.age", 1 if i % 2 == 0 else -1)),
    "incr-ints": (["big:ints100k"], "JSON.NUMINCRBY", 100, lambda d, i, r: ("JSON.NUMINCRBY", "big:ints100k", "$[%d]" % r.randrange(100000), 1)),
    "get-order": (["order"], "JSON.GET", 100, lambda d, i, r: ("JSON.GET", key("o", r))),
    "get-profile": (["profile"], "JSON.GET", 100, lambda d, i, r: ("JSON.GET", key("p", r))),
    "set-age": (["profile"], "JSON.SET", 100, lambda d, i, r: ("JSON.SET", key("p", r), "$.age", 18 + i % 70)),
    "set-profile": (["profile"], "JSON.SET", 100, lambda d, i, r: ("JSON.SET", key("p", r), ".", d["profile"][i % K])),
    "get-emb-short": (["big:emb_short"], "JSON.GET", 20, lambda d, i, r: ("JSON.GET", "big:emb_short")),
    "set-emb-short": (["big:emb_short"], "JSON.SET", 20, lambda d, i, r: ("JSON.SET", "big:tmp3", ".", d["big:emb_short"])),
    "get-records": (["big:records100k"], "JSON.GET", 1, lambda d, i, r: ("JSON.GET", "big:records100k")),
}
PREFIX = {"profile": "p", "order": "o"}


def server_pid(srv):
    pid = srv.p.pid
    kids = subprocess.run(["pgrep", "-P", str(pid)], capture_output=True, text=True).stdout.split()
    return int(kids[0]) if kids else pid


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--module")
    ap.add_argument("--op", required=True, choices=sorted(OPS))
    ap.add_argument("--tag", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--secs", type=int, default=6)
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    os.sched_setaffinity(0, {60})
    shapes, stat, depth, gen = OPS[a.op]
    data = {}
    for s in shapes:
        if s.startswith("big:"):
            data[s] = bench.gen(s[4:])[0]
        else:
            data[s] = bench.gen(s, K)
    srv = bench.Server(a.server, a.module, "62,63")
    try:
        c = srv.c
        for s in shapes:
            if s.startswith("big:"):
                c.cmd("JSON.SET", s, ".", data[s])
            else:
                bench.load(c, PREFIX[s], data[s])
        r = random.Random(3)
        chunks = []
        for j in range(400 if depth > 1 else 40):
            chunks.append(b"".join(bench.Conn.enc(*gen(data, j * depth + n, r)) for n in range(depth)))
        stop = threading.Event()

        def drive():
            c2 = bench.Conn(srv.sock)
            j = 0
            while not stop.is_set():
                c2.pipeline(chunks[j % len(chunks)], depth)
                j += 1

        t = threading.Thread(target=drive, daemon=True)
        t.start()
        time.sleep(1.5)
        pid = server_pid(srv)
        base = os.path.join(a.out, "%s-%s" % (a.op, a.tag))
        # Counters per call
        c.cmd("CONFIG", "RESETSTAT")
        st = subprocess.run(["perf", "stat", "-x", ",", "-e", ",".join(EVENTS), "-p", str(pid), "--", "sleep", str(a.secs)],
                            capture_output=True, text=True).stderr
        usec1, calls1, failed1 = bench.cmdstat(c, stat)
        counters = {}
        for line in st.splitlines():
            f = line.split(",")
            if len(f) > 3 and f[0].replace(".", "").isdigit():
                counters[f[2]] = float(f[0])
        # Samples by library and symbol
        c.cmd("CONFIG", "RESETSTAT")
        pdata = base + ".data"
        subprocess.run(["perf", "record", "-q", "-e", "cycles:u", "-F", "2999", "-p", str(pid), "-o", pdata, "--", "sleep", str(a.secs)], check=False)
        usec2, calls2, failed2 = bench.cmdstat(c, stat)
        stop.set()
        t.join(timeout=10)
        with open(base + ".txt", "w") as f:
            f.write("op %s  tag %s  server %s  module %s\n" % (a.op, a.tag, a.server, a.module))
            f.write("stat window: usec_per_call %s  calls %d  failed %d\n" % (usec1, calls1, failed1))
            for e in EVENTS:
                v = counters.get(e)
                f.write("  %-24s %14.1f per call\n" % (e, v / calls1 if v is not None and calls1 else float("nan")))
            f.write("record window: usec_per_call %s  calls %d  failed %d\n" % (usec2, calls2, failed2))
            for sort in ("dso", "dso,sym"):
                out = subprocess.run(["perf", "report", "-i", pdata, "--stdio", "--no-children", "--sort", sort, "--percent-limit", "0.4"],
                                     capture_output=True, text=True).stdout
                f.write("-- by %s\n" % sort)
                f.write("\n".join(l[:160] for l in out.splitlines() if l.strip() and not l.startswith("#")) + "\n")
        print(open(base + ".txt").read())
    finally:
        srv.stop()


main()
