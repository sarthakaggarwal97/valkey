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
        return "%.2f ms" % (us / 1000)
    return "%.2f µs" % us


def x(r):
    return "%.1f" % r


MOD, RS_MOD = ops("graviton-vj-current/b-current-*.json")
BI, RS_BI = ops("graviton-vj-current/b-fast-*.json")
RUST, RS_RUST = ops("graviton-rust-tuned/b-rust3tuned-*.json")
TUNED, RS_TUNED = ops("vj-tuned/b-tuned-*.json")
GROUPS = [("", "Small documents: a session (307 bytes), a user profile (596 bytes) and an order (747 bytes)"),
          ("obj100: ", "An object with 100 fields (1.6 KB)"),
          ("records: ", "An array of 100,000 records (8.1 MB)"),
          ("emb_full: ", "An array of 1,536 floating-point numbers at full precision (32 KB)"),
          ("emb_short: ", "An array of 1,536 numbers with six decimals (15 KB)"),
          ("ints100k: ", "An array of 100,000 integers (1 MB)"),
          ("str10k: ", "An array of 10,000 short strings (135 KB)")]
names = [n for n in MOD if not n.startswith("core: ")]
BACKGROUND = "Not a like-for-like speed: Built-in JSON and the Rust port free the memory afterward on a background thread"
RENAME = {"add member $.extra": "add field $.extra", "del member $.extra": "del field $.extra", "get $.bio (last member)": "get $.bio (last field)",
          "del key + set profile": "del key", "get .address.city (legacy)": "get .address.city (old path syntax)",
          "records: del key (free)": "del key, time on the main thread", "records: filter price>499": "get $[?(@.price>499)]", "records: get $[50000].name": "get $[n].name"}
print("<details>\n<summary>All %d operations we measured</summary>\n" % len(names))
print("- Times are `usec_per_call` from `INFO commandstats`, in µs or, for the largest documents, in ms.")
print("- Sizes in the headings are the size of the JSON text.")
print("- Operations are named by command and path: `get $.address.city` is `JSON.GET key $.address.city`. Paths under `$.items` are on the order document, and `$[n]` is a different random index on every call.")
print("- Optimized valkey-json is faster than Built-in JSON on three operations: reading each of the two number arrays whole, and one increment in the 100-field object.")
print("- \"valkey-json, optimized\" is option 1 below: valkey-json with faster code. \"Rust port of Built-in JSON\" is option 4: Built-in JSON's layout and byte formats, written in Rust as a module. It does not implement every command.")
print("- valkey-json is its `unstable` branch as of November 2026. The optimized build is based on the April 2026 branch, which measures within 1% of it.\n")
for prefix, title in GROUPS:
    rows = [n for n in names if (n.startswith(prefix) if prefix else ": " not in n)]
    print("**%s**\n" % title)
    print("| Operation | valkey-json | valkey-json, optimized | Rust port of Built-in JSON | Built-in JSON | Built-in JSON against valkey-json |")
    print("|---|---:|---:|---:|---:|---:|")
    for n in rows:
        last = BACKGROUND if n == "records: del key (free)" else "%s× faster" % x(MOD[n] / BI[n])
        print("| `%s` | %s | %s | %s | %s | %s |" % (RENAME.get(n, n[len(prefix):]), t(MOD[n]), t(TUNED[n]), t(RUST.get(n)), t(BI[n]), last))
    print()
print("</details>\n")

SHAPES = {"session": "Session record", "profile": "User profile", "order": "Order with line items",
          "obj100": "Object with 100 integer fields", "records100k": "Array of 100,000 records",
          "emb_full": "1,536 floating-point numbers at full precision", "emb_short": "1,536 numbers with six decimals",
          "ints100k": "Array of 100,000 integers", "str10k": "Array of 10,000 short strings"}
def less(a, b):
    p = round(100 * (a - b) / a)
    return "%d%% less" % p if p else "No change"


def mem(rs):
    """Per shape, the median over the runs of each memory figure."""
    return {s: {k: st.median(m[k] for r in rs for m in r["memory"] if m["shape"] == s)
                for k in ("text_bytes_avg", "used_memory_per_key")} for s in SHAPES}


mm, mb, mt, mr = mem(RS_MOD), mem(RS_BI), mem(RS_TUNED), mem(RS_RUST)
print("<details>\n<summary>Memory for each kind of document</summary>\n")
print("Each figure is server memory per key in bytes, including the key name and its entry in the keyspace. Field names live in a table shared by all keys, and these documents repeat their field names from key to key. We did not measure documents whose field names are all different, which would save less.\n")
print("| Document | JSON text (bytes) | valkey-json (bytes) | valkey-json, optimized (bytes) | Rust port of Built-in JSON (bytes) | Built-in JSON (bytes) | Change |")
print("|---|---:|---:|---:|---:|---:|---:|")
for s, title in SHAPES.items():
    a, b = mm[s]["used_memory_per_key"], mb[s]["used_memory_per_key"]
    print("| %s | %s | %s | %s | %s | %s | %s |" % (title, *("{:,}".format(round(v)) for v in (mm[s]["text_bytes_avg"], a, mt[s]["used_memory_per_key"], mr[s]["used_memory_per_key"], b)), less(a, b)))
print("\n</details>\n")


XM, _ = ops("x86-rust/b-module-*.json")
XB, _ = ops("x86-rust/b-fast-*.json")
FIVE = [("set profile (replace)", "`JSON.SET` the whole document"), ("get profile", "`JSON.GET` the whole document"),
        ("get $.address.city", "`JSON.GET` one field"), ("set $.address.city (nested)", "`JSON.SET` one field"),
        ("numincrby $.age 1", "`JSON.NUMINCRBY` one field")]
print("<details>\n<summary>The same five operations on x86-64</summary>\n")
print("Each figure is server time per command, in µs, on an Intel Xeon Platinum 8275CL, against valkey-json as of April 2026.\n")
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
p = [r["persist"] for r in RS_MOD], [r["persist"] for r in RS_BI]
print("save/load", [(round(st.median(x["save_sec"] for x in q), 2), round(st.median(x["load_sec"] for x in q), 2)) for q in p], file=sys.stderr)
