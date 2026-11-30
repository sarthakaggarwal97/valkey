#!/usr/bin/env python3
"""Real-workload benchmark: NYC taxi trips, Bluesky posts and events, and Twitter API tweets.

  workload.py --server BIN [--module SO] --name NAME --out FILE.json --data DIR --bench valkey-benchmark
              [--server-cpu 62,63] [--client-cpus 40-59]

For each dataset, on a fresh keyspace: load every document with pipelined JSON.SET, record
memory per key, check that a sample of documents reads back equal to the source, time a set of
operations on random keys (server-side time per call from INFO commandstats), time SAVE and a
reload, and for two datasets measure throughput with valkey-benchmark (50 clients)."""
import argparse, json, os, random, re, subprocess, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bench
from bench import Conn


def lines(path, keep=None):
    with open(path, "rb") as f:
        for line in f:
            line = line.rstrip(b"\n")
            if line and (keep is None or keep(line)):
                yield line


def datasets(data):
    tw = json.load(open(os.path.join(data, "twitter.json")))["statuses"]
    tweets = [json.dumps(t, ensure_ascii=False, separators=(",", ":")).encode() for t in tw]
    return [
        ("nyc_taxis", "trip", lambda: lines(os.path.join(data, "nyc.jsonl")), [
            ("GET whole trip", "JSON.GET", lambda k: [("JSON.GET", k)]),
            ("GET $.fare_amount", "JSON.GET", lambda k: [("JSON.GET", k, "$.fare_amount")]),
            ("GET three fields", "JSON.GET",
             lambda k: [("JSON.GET", k, "$.pickup_datetime", "$.trip_distance", "$.total_amount")]),
            ("GET $.pickup_location[1]", "JSON.GET", lambda k: [("JSON.GET", k, "$.pickup_location[1]")]),
            ("NUMINCRBY $.tip_amount 1", "JSON.NUMINCRBY", lambda k: [("JSON.NUMINCRBY", k, "$.tip_amount", "1")]),
            ("SET $.payment_type, same size", "JSON.SET", lambda k: [("JSON.SET", k, "$.payment_type", '"1"')]),
            ("SET $.store_and_fwd_flag, longer", "JSON.SET",
             lambda k: [("JSON.SET", k, "$.store_and_fwd_flag", '"stored"')]),
        ], [("JSON.GET trip:__rand_int__ $.fare_amount", ["JSON.GET", "trip:__rand_int__", "$.fare_amount"]),
            ("JSON.NUMINCRBY trip:__rand_int__ $.tip_amount 1",
             ["JSON.NUMINCRBY", "trip:__rand_int__", "$.tip_amount", "1"])]),
        ("bluesky_posts", "post",
         lambda: lines(os.path.join(data, "bsky.jsonl"), lambda l: b'"collection":"app.bsky.feed.post"' in l and b'"operation":"create"' in l), [
            ("GET whole post", "JSON.GET", lambda k: [("JSON.GET", k)]),
            ("GET $.commit.record.text", "JSON.GET", lambda k: [("JSON.GET", k, "$.commit.record.text")]),
            ("GET $..uri (recursive)", "JSON.GET", lambda k: [("JSON.GET", k, "$..uri")]),
            ("SET $.commit.record.text", "JSON.SET",
             lambda k: [("JSON.SET", k, "$.commit.record.text", '"edited: a slightly longer post text than before"')]),
            ("ARRAPPEND $.commit.record.langs", "JSON.ARRAPPEND",
             lambda k: [("JSON.ARRAPPEND", k, "$.commit.record.langs", '"de"')]),
            ("NUMINCRBY $.time_us 1", "JSON.NUMINCRBY", lambda k: [("JSON.NUMINCRBY", k, "$.time_us", "1")]),
        ], [("JSON.GET post:__rand_int__ $.commit.record.text",
             ["JSON.GET", "post:__rand_int__", "$.commit.record.text"])]),
        ("bluesky_events", "ev", lambda: lines(os.path.join(data, "bsky.jsonl")), [
            ("GET whole event", "JSON.GET", lambda k: [("JSON.GET", k)]),
            ("GET $.commit.collection", "JSON.GET", lambda k: [("JSON.GET", k, "$.commit.collection")]),
        ], []),
        ("twitter_tweets", "tweet", lambda: (tweets[i % len(tweets)] for i in range(100000)), [
            ("GET whole tweet", "JSON.GET", lambda k: [("JSON.GET", k)]),
            ("GET $.text", "JSON.GET", lambda k: [("JSON.GET", k, "$.text")]),
            ("GET $.user.screen_name", "JSON.GET", lambda k: [("JSON.GET", k, "$.user.screen_name")]),
            ("GET $.entities.hashtags[*].text", "JSON.GET",
             lambda k: [("JSON.GET", k, "$.entities.hashtags[*].text")]),
            ("GET $..id (recursive)", "JSON.GET", lambda k: [("JSON.GET", k, "$..id")]),
            ("NUMINCRBY $.retweet_count 1", "JSON.NUMINCRBY", lambda k: [("JSON.NUMINCRBY", k, "$.retweet_count", "1")]),
            ("SET $.text", "JSON.SET", lambda k: [("JSON.SET", k, "$.text", '"an edited tweet"')]),
        ], []),
    ]


def key(prefix, i):
    return "%s:%012d" % (prefix, i)  # the same form as valkey-benchmark's __rand_int__


def run_dataset(srv, a, name, prefix, source, ops, tput):
    c = srv.c
    c.cmd("FLUSHALL", "SYNC")
    base = bench.used_memory(c)
    c.cmd("CONFIG", "RESETSTAT")
    n, text, batch, sample = 0, 0, [], {}
    rnd = random.Random(11)
    t0 = time.perf_counter()
    for doc in source():
        batch.append(Conn.enc("JSON.SET", key(prefix, n), ".", doc))
        if rnd.random() < 0.002:
            sample[n] = doc
        n += 1
        text += len(doc)
        if len(batch) == 500:
            e, s = c.pipeline(b"".join(batch), len(batch))
            assert e == 0, s
            batch = []
    if batch:
        e, s = c.pipeline(b"".join(batch), len(batch))
        assert e == 0, s
    load_s = time.perf_counter() - t0
    set_usec = bench.cmdstat(c, "JSON.SET")[0]
    mem = bench.used_memory(c) - base
    mismatches = sum(json.loads(c.cmd("JSON.GET", key(prefix, i))) != json.loads(d) for i, d in sample.items())
    row = {"dataset": name, "keys": n, "text_bytes_per_doc": round(text / n, 1), "load_seconds": round(load_s, 3),
           "load_docs_per_sec": round(n / load_s), "load_set_usec": set_usec, "memory_bytes": mem,
           "memory_per_key": round(mem / n, 1), "roundtrip_checked": len(sample), "roundtrip_mismatches": mismatches,
           "ops": [], "throughput": []}
    print("%-15s %8d keys  %6.0f B text  %7.1f B/key  load %.2fs (%.2f us/SET)  roundtrip %d/%d" % (
        name, n, text / n, mem / n, load_s, set_usec, len(sample) - mismatches, len(sample)), flush=True)

    for label, stat, f in ops:
        iters = 100000 if "whole" in label or "recursive" in label else 200000
        r = bench.run_op(c, label, stat, iters, lambda i, rnd: f(key(prefix, rnd.randrange(n))))
        row["ops"].append(r)
        print("    %-36s %8.2f us  p99 %6s  errors %d %s" % (label, r["usec_per_call"], r["p99"], r["errors"],
                                                             r["error_sample"] or ""), flush=True)

    for label, args in tput:
        out = subprocess.run(["taskset", "-c", a.client_cpus, a.bench, "-s", srv.sock, "-c", "50", "-P", "16",
                              "--threads", "8", "-n", "3000000", "-r", str(n), "-q"] + args,
                             capture_output=True, text=True).stdout
        m = re.findall(r"([\d.]+) requests per second", out)
        rps = float(m[-1]) if m else None
        row["throughput"].append({"op": label, "rps": rps})
        print("    50 clients: %-46s %s req/s" % (label, rps), flush=True)

    t0 = time.perf_counter()
    c.cmd("SAVE")
    row["save_seconds"] = round(time.perf_counter() - t0, 3)
    row["rdb_bytes"] = os.path.getsize(os.path.join(srv.dir, "dump.rdb"))
    t0 = time.perf_counter()
    c.cmd("DEBUG", "RELOAD", "NOSAVE")
    row["load_rdb_seconds"] = round(time.perf_counter() - t0, 3)
    assert c.cmd("DBSIZE") == n
    print("    SAVE %.2fs  RDB %d bytes  reload %.2fs" % (row["save_seconds"], row["rdb_bytes"],
                                                         row["load_rdb_seconds"]), flush=True)
    return row


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--module")
    ap.add_argument("--name", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--data", required=True)
    ap.add_argument("--bench", required=True)
    ap.add_argument("--server-cpu", default="62,63")
    ap.add_argument("--client-cpus", default="40-59")
    ap.add_argument("--only")
    a = ap.parse_args()
    srv = bench.Server(a.server, a.module, a.server_cpu)
    res = {"name": a.name, "datasets": []}
    try:
        for name, prefix, source, ops, tput in datasets(a.data):
            if a.only and not re.search(a.only, name):
                continue
            res["datasets"].append(run_dataset(srv, a, name, prefix, source, ops, tput))
    finally:
        srv.stop()
    json.dump(res, open(a.out, "w"), indent=1)


if __name__ == "__main__":
    main()
