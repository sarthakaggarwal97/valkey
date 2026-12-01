#!/usr/bin/env python3
"""Print the collapsible tables of the upstream proposal from the result files.

  issue_tables.py > tables.md"""
import glob, json, os, statistics as st, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
R = os.path.join(HERE, "results")


def ops(pat):
    rs = [json.load(open(f)) for f in sorted(glob.glob(os.path.join(R, pat)))]
    assert len(rs) == 3, pat
    d = {}
    for r in rs:
        for o in r["ops"]:
            if not (o.get("errors") or o.get("failed")):
                d.setdefault(o["op"], []).append(o["usec_per_call"])
    return {k: st.median(v) for k, v in d.items() if len(v) == 3}, rs


def t(us):
    if us is None:
        return "not implemented"
    if us >= 1000:
        return ("%.2f ms" if us < 100000 else "%.0f ms") % (us / 1000)
    return "%.2f µs" % us


def x(r):
    return "%.1f" % r if r < 10 else "{:,}".format(round(r))


MOD, RS_MOD = ops("graviton-rust/b-module-*.json")
BI, RS_BI = ops("graviton-rust/b-fast-*.json")
RUST, RS_RUST = ops("graviton-rust/b-rust3-*.json")
TUNED, RS_TUNED = ops("vj-tuned/b-tuned-*.json")
GROUPS = [("", "Small documents: a session (307 bytes), a user profile (596 bytes) and an order (747 bytes)"),
          ("obj100: ", "An object with 100 members (1.6 KB)"),
          ("records: ", "An array of 100,000 records (8.1 MB)"),
          ("emb_full: ", "An array of 1,536 floating-point numbers at full precision (32 KB)"),
          ("emb_short: ", "An array of 1,536 numbers with six decimals (15 KB)"),
          ("ints100k: ", "An array of 100,000 integers (1 MB)"),
          ("str10k: ", "An array of 10,000 short strings (135 KB)")]
names = [n for n in MOD if not n.startswith("core: ")]
RENAME = {"del key + set profile": "del key", "get .address.city (legacy)": "get .address.city (old path syntax)",
          "records: del key (free)": "del key (frees 8.1 MB)", "records: filter price>499": "get $[?(@.price>499)]"}
print("<details>\n<summary>All %d operations we measured</summary>\n" % len(names))
print("Time the server spends on one command, on Graviton3. Every figure on this page is the median of three runs. Operations are named by command and path: `get $.address.city` is `JSON.GET key $.address.city`. "
      "Paths under `$.items` are on the order document. Optimised valkey-json is faster than Built-in JSON on three operations: reading each of the two number arrays whole, and one increment in the 100-member object. "
      "The Rust version does not implement every command.\n")
for prefix, title in GROUPS:
    rows = [n for n in names if (n.startswith(prefix) if prefix else ": " not in n)]
    print("**%s**\n" % title)
    print("| Operation | valkey-json | valkey-json, optimised | Same design in Rust | Built-in JSON | Built-in JSON against valkey-json |")
    print("|---|---:|---:|---:|---:|---:|")
    for n in rows:
        print("| `%s` | %s | %s | %s | %s | %s× faster |" % (RENAME.get(n, n[len(prefix):]), t(MOD[n]), t(TUNED[n]), t(RUST.get(n)), t(BI[n]), x(MOD[n] / BI[n])))
    print()
print("</details>\n")

SHAPES = {"session": "Session record", "profile": "User profile", "order": "Order with line items",
          "obj100": "Object with 100 integer members", "records100k": "Array of 100,000 records",
          "emb_full": "1,536 floating-point numbers at full precision", "emb_short": "1,536 numbers with six decimals",
          "ints100k": "Array of 100,000 integers", "str10k": "Array of 10,000 short strings"}
mm = {m["shape"]: m for m in RS_MOD[0]["memory"]}
mb = {m["shape"]: m for m in RS_BI[0]["memory"]}
mt = {m["shape"]: m for m in RS_TUNED[0]["memory"]}
mr = {m["shape"]: m for m in RS_RUST[0]["memory"]}
print("<details>\n<summary>Memory for each kind of document</summary>\n")
print("Bytes of server memory per key, including the key name. The array of short strings is the one kind that does not shrink.\n")
print("| Document | JSON text | valkey-json | valkey-json, optimised | Same design in Rust | Built-in JSON | Built-in JSON as a share of valkey-json |")
print("|---|---:|---:|---:|---:|---:|---:|")
for s, title in SHAPES.items():
    a, b = mm[s]["used_memory_per_key"], mb[s]["used_memory_per_key"]
    print("| %s | %s | %s | %s | %s | %s | %d%% |" % (title, *("{:,}".format(round(v)) for v in (mm[s]["text_bytes_avg"], a, mt[s]["used_memory_per_key"], mr[s]["used_memory_per_key"], b)), round(100 * b / a)))
print("\n</details>\n")


def clients(name):
    d = {}
    for f in sorted(glob.glob(os.path.join(R, "clients-graviton/c-%s-*.json" % name))):
        for r in json.load(open(f))["rows"]:
            d.setdefault((r["workload"], r["pipeline"]), []).append(r["rps"])
    return {k: st.median(v) for k, v in d.items()}


CM, CB = clients("module"), clients("builtin")
WL = [("string-get", "`GET` on a plain string, for reference", "596-byte string"),
      ("set-root-small", "`JSON.SET key $ <document>`", "User profile"),
      ("get-small", "`JSON.GET key`", "User profile"),
      ("get-path", "`JSON.GET key $.address.city`", "User profile"),
      ("get-3-paths", "`JSON.GET key $.name $.age $.address.city`", "User profile"),
      ("set-path", "`JSON.SET key $.address.city \"Springfield\"`", "User profile"),
      ("numincrby-int", "`JSON.NUMINCRBY key $.age 1`", "User profile"),
      ("numincrby-float", "`JSON.NUMINCRBY key $.score 0.25`", "User profile"),
      ("toggle", "`JSON.TOGGLE key $.active`", "User profile"),
      ("arrlen", "`JSON.ARRLEN key $.tags`", "User profile"),
      ("arrappend", "`JSON.ARRAPPEND key $.tags \"x\"`", "User profile"),
      ("arrpop", "`JSON.ARRPOP key $.tags`", "User profile"),
      ("merge", "`JSON.MERGE key $.prefs {...}`", "User profile"),
      ("mget-10", "`JSON.MGET` of 10 keys, `$.name`", "User profile"),
      ("mset-3-keys", "`JSON.MSET` of 3 keys, `$.age`", "User profile"),
      ("get-medium", "`JSON.GET key`", "Array of 40 records, 3 KB"),
      ("get-medium-index", "`JSON.GET key $[20].name`", "Array of 40 records"),
      ("get-medium-filter", "`JSON.GET key $[?(@.price>900)].id`", "Array of 40 records"),
      ("get-medium-descent", "`JSON.GET key $..price`", "Array of 40 records"),
      ("set-medium-element", "`JSON.SET key $[20].qty 5`", "Array of 40 records"),
      ("get-large", "`JSON.GET key`", "Array of 4,000 records, 300 KB"),
      ("get-large-descent", "`JSON.GET key $..price`", "Array of 4,000 records")]
assert len(WL) == 22
print("<details>\n<summary>Requests per second as a client sees them</summary>\n")
print("`valkey-benchmark` with 50 connections on Graviton3, each sending 16 commands at a time. "
      "Plain `GET` tops out near 800,000 requests per second in this setup, so figures close to that are limited by the benchmark client and not by JSON.\n")
print("| Command | Document | valkey-json | Built-in JSON |")
print("|---|---|---:|---:|")
for w, cmd, doc in WL:
    print("| %s | %s | %s | %s |" % (cmd, doc, *("{:,}".format(round(x)) for x in (CM[(w, 16)], CB[(w, 16)]))))
print("\n</details>\n")

XM, _ = ops("x86-rust/b-module-*.json")
XB, _ = ops("x86-rust/b-fast-*.json")
FIVE = [("set profile (replace)", "`JSON.SET` the whole document"), ("get profile", "`JSON.GET` the whole document"),
        ("get $.address.city", "`JSON.GET` one field"), ("set $.address.city (nested)", "`JSON.SET` one field"),
        ("numincrby $.age 1", "`JSON.NUMINCRBY` one field")]
print("<details>\n<summary>The same five operations on x86-64</summary>\n")
print("Time the server spends on one command, on an Intel Xeon Platinum 8275CL.\n")
print("| On the 596-byte user profile | valkey-json | Built-in JSON | Change |")
print("|---|---:|---:|---:|")
for n, title in FIVE:
    print("| %s | %s | %s | %.1f× faster |" % (title, t(XM[n]), t(XB[n]), XM[n] / XB[n]))
print("\n</details>\n")
print("HEADLINE", file=sys.stderr)
for n, title in FIVE:
    print("| %s | %s | %s | %.1f× faster |" % (title, t(MOD[n]), t(BI[n]), MOD[n] / BI[n]), file=sys.stderr)
    print("    tuned %.2f (%.2fx)  rust %.2f (%.2fx slower than C)" % (TUNED[n], MOD[n] / TUNED[n], RUST[n], RUST[n] / BI[n]), file=sys.stderr)
print("HGET", MOD["core: HGET name"], BI["core: HGET name"], "profile mem", mm["profile"]["used_memory_per_key"], mb["profile"]["used_memory_per_key"], file=sys.stderr)
print("medium/large text bytes", json.load(open(os.path.join(R, "clients-graviton/c-module-1.json")))["text_bytes"], file=sys.stderr)
p = [r["persist"] for r in RS_MOD], [r["persist"] for r in RS_BI]
print("save/load", [(round(st.median(x["save_sec"] for x in q), 2), round(st.median(x["load_sec"] for x in q), 2)) for q in p], file=sys.stderr)
