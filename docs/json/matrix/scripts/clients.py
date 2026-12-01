#!/usr/bin/env python3
"""What a client sees: throughput and latency percentiles with 50 connections, pipeline 16 and pipeline 1.

  clients.py --server BIN [--module SO] --name NAME --out FILE.json --bench valkey-benchmark
             [--server-cpu 62,63] [--client-cpus 40-59]

Drives the server with valkey-benchmark (8 threads) over a unix socket and records requests per
second and the p50 and p99 latency that valkey-benchmark reports for each workload."""
import argparse, json, os, random, subprocess, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bench

K = 100000  # keys of the small shape


def records(n, seed):
    r = random.Random(seed)
    return json.dumps([{"id": i, "name": "item-%d" % i, "price": round(r.uniform(1, 999), 2), "qty": r.randrange(1, 9),
                        "tags": ["t%d" % r.randrange(20), "t%d" % r.randrange(20)]} for i in range(n)],
                      separators=(",", ":"))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--module")
    ap.add_argument("--name", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--bench", required=True)
    ap.add_argument("--server-cpu", default="62,63")
    ap.add_argument("--client-cpus", default="40-59")
    ap.add_argument("--scale", type=float, default=1.0)
    a = ap.parse_args()

    small = bench.gen("profile", K)
    medium, large = records(40, 1), records(4000, 2)
    srv = bench.Server(a.server, a.module, a.server_cpu)
    c = srv.c
    res = {"name": a.name, "server": a.server, "module": a.module, "rows": [],
           "text_bytes": {"small": len(small[0]), "medium": len(medium), "large": len(large)}}
    try:
        batch = []
        for i, d in enumerate(small):
            batch.append(bench.Conn.enc("JSON.SET", "p:%012d" % i, ".", d))
            batch.append(bench.Conn.enc("SET", "s:%012d" % i, d))
            if len(batch) >= 400 or i == K - 1:
                e, s = c.pipeline(b"".join(batch), len(batch))
                assert e == 0, s
                batch = []
        for i in range(1000):
            c.cmd("JSON.SET", "m:%012d" % i, ".", medium)
        for i in range(10):
            c.cmd("JSON.SET", "l:%012d" % i, ".", large)
        P = "p:__rand_int__"
        M = "m:__rand_int__"
        L = "l:__rand_int__"
        doc = small[0]
        fast, mid, slow = 2000000, 200000, 4000
        W = [  # name, keyspace, requests at pipeline 16, command
            ("string-get", K, fast, ["GET", "s:__rand_int__"]),
            ("string-set", K, fast, ["SET", "s:__rand_int__", doc]),
            ("set-root-small", K, fast, ["JSON.SET", P, ".", doc]),
            ("get-small", K, fast, ["JSON.GET", P]),
            ("get-path", K, fast, ["JSON.GET", P, "$.address.city"]),
            ("get-path-legacy", K, fast, ["JSON.GET", P, ".address.city"]),
            ("get-3-paths", K, fast, ["JSON.GET", P, "$.name", "$.age", "$.address.city"]),
            ("set-path", K, fast, ["JSON.SET", P, "$.address.city", '"Springfield"']),
            ("numincrby-int", K, fast, ["JSON.NUMINCRBY", P, "$.age", "1"]),
            ("numincrby-float", K, fast, ["JSON.NUMINCRBY", P, "$.score", "0.25"]),
            ("toggle", K, fast, ["JSON.TOGGLE", P, "$.active"]),
            ("arrlen", K, fast, ["JSON.ARRLEN", P, "$.tags"]),
            ("arrappend", K, fast, ["JSON.ARRAPPEND", P, "$.tags", '"x"']),
            ("arrpop", K, fast, ["JSON.ARRPOP", P, "$.tags"]),
            ("merge", K, fast, ["JSON.MERGE", P, "$.prefs", '{"theme":"dark","lang":null}']),
            ("mget-10", K, mid * 3, ["JSON.MGET"] + [P] * 10 + ["$.name"]),
            ("mset-3-keys", K, mid * 3, ["JSON.MSET", P, "$.age", "30", P, "$.age", "31", P, "$.age", "32"]),
            ("get-medium", 1000, mid * 2, ["JSON.GET", M]),
            ("get-medium-index", 1000, fast, ["JSON.GET", M, "$[20].name"]),
            ("get-medium-filter", 1000, mid, ["JSON.GET", M, "$[?(@.price>900)].id"]),
            ("get-medium-descent", 1000, mid, ["JSON.GET", M, "$..price"]),
            ("set-medium-element", 1000, fast, ["JSON.SET", M, "$[20].qty", "5"]),
            ("get-large", 10, slow, ["JSON.GET", L]),
            ("get-large-descent", 10, slow, ["JSON.GET", L, "$..price"]),
        ]
        errs_before = int(bench.info(c, "stats").get("total_error_replies", 0))
        for name, space, n16, cmd in W:
            for pipe in (16, 1):
                n = max(1000, int((n16 if pipe == 16 else max(n16 // 4, 2000)) * a.scale))
                out = subprocess.run(["taskset", "-c", a.client_cpus, a.bench, "-s", srv.sock, "-c", "50", "-P", str(pipe),
                                      "--threads", "8", "-n", str(n), "-r", str(space), "--csv"] + cmd,
                                     capture_output=True, text=True).stdout
                lines = [l for l in out.splitlines() if l.strip()]
                errs = int(bench.info(c, "stats").get("total_error_replies", 0))
                if len(lines) < 2:
                    # valkey-benchmark stops on an error reply: the build does not support this command.
                    row = {"workload": name, "pipeline": pipe, "requests": n, "rps": None, "p50_ms": None, "p99_ms": None,
                           "error_replies": errs - errs_before}
                    errs_before = errs
                    res["rows"].append(row)
                    print("%-20s P%-2d not supported (%d error replies)" % (name, pipe, row["error_replies"]), flush=True)
                    continue
                # The first column is the command itself, which may hold commas: take the numeric columns
                # from the right and name them from the header.
                head = [h.strip('"') for h in lines[0].split(",")][1:]
                nums = dict(zip(head, [float(x.strip('"')) for x in lines[-1].rsplit(",", len(head))[1:]]))
                row = {"workload": name, "pipeline": pipe, "requests": n, "rps": nums["rps"], "p50_ms": nums["p50_latency_ms"],
                       "p99_ms": nums["p99_latency_ms"], "error_replies": errs - errs_before}
                errs_before = errs
                res["rows"].append(row)
                print("%-20s P%-2d %10.0f req/s  p50 %7.3f ms  p99 %7.3f ms" % (name, pipe, row["rps"], row["p50_ms"],
                                                                              row["p99_ms"]), flush=True)
        st = bench.info(c, "errorstats")
        res["errorstats"] = st
        print("errorstats:", st, flush=True)
    finally:
        srv.stop()
    json.dump(res, open(a.out, "w"), indent=1)


main()
