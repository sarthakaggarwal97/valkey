#!/usr/bin/env python3
"""Equality smoke for the fast recursive descent.

Starts the ORIGINAL c-builtin server (branch json-builtin-module, built in
../valkey-json-builtin) and the NEW one (this worktree), loads every file of
bench_v2/data into both, and asserts byte-equal replies for
  1. every op of bench_v2.build_ops (the --dry-run list),
  2. extra descent reads and writes built from each document's own keys,
  3. descent on scalar roots, deep documents and removed members,
  4. random documents and random descent paths, with the default packing caps
     and with caps small enough to force the spine (non-packed) form.
Writes SMOKE_PASS.md only when every reply is equal.
"""
import glob
import io
import json
import os
import random
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
BUILD = os.path.dirname(HERE)
BENCH = os.path.join(BUILD, "bench_v2")
DATA = os.path.join(BENCH, "data")
OLD_SERVER = os.path.join(BUILD, "valkey-json-builtin/src/valkey-server")
NEW_SERVER = os.path.join(HERE, "src/valkey-server")
PASS_FILE = os.path.join(HERE, "SMOKE_PASS.md")
SEED = int(os.environ.get("SMOKE_SEED", "7"))
RANDOM_DOCS = int(os.environ.get("SMOKE_RANDOM_DOCS", "300"))

sys.path.insert(0, BENCH)
import bench_v2  # noqa: E402
import redis  # noqa: E402

LOG = io.StringIO()


def out(s=""):
    print(s, flush=True)
    LOG.write(s + "\n")


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


class Srv:
    def __init__(self, name, binary):
        self.name, self.binary = name, binary
        self.tmp = tempfile.mkdtemp(prefix="smokecf_%s_" % name, dir="/tmp")
        self.port = free_port()
        self.proc = None

    def start(self):
        cmd = [self.binary, "--port", str(self.port), "--bind", "127.0.0.1", "--save", "", "--appendonly", "no",
               "--daemonize", "no", "--dir", self.tmp, "--enable-debug-command", "yes", "--protected-mode", "no"]
        log = open(os.path.join(self.tmp, "server.log"), "wb")
        self.proc = subprocess.Popen(cmd, stdout=log, stderr=subprocess.STDOUT, cwd=self.tmp)
        deadline = time.time() + 30
        while time.time() < deadline:
            if self.proc.poll() is not None:
                raise RuntimeError("%s exited: %s" % (self.name, open(os.path.join(self.tmp, "server.log")).read()[-2000:]))
            try:
                r = redis.Redis(port=self.port, socket_timeout=600)
                r.ping()
                self.r = r
                return r
            except Exception:
                time.sleep(0.1)
        raise RuntimeError("%s did not start" % self.name)

    def stop(self):
        if self.proc and self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(10)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait()
        shutil.rmtree(self.tmp, ignore_errors=True)


def call(r, *argv):
    try:
        return r.execute_command(*argv)
    except redis.exceptions.ResponseError as e:
        return ("ERR", str(e))
    except Exception as e:  # a dropped connection is a crash
        return ("EXC", repr(e))


class Checker:
    def __init__(self, old, new):
        self.old, self.new = old, new
        self.count = 0
        self.failures = []

    def both(self, *argv, label=""):
        a = call(self.old, *argv)
        b = call(self.new, *argv)
        self.count += 1
        if a != b:
            short = [str(x)[:80] for x in argv]
            self.failures.append("%s %s\n    old=%s\n    new=%s" % (label, short, str(a)[:200], str(b)[:200]))
            return False
        return True

    def load(self, key, raw):
        for r in (self.old, self.new):
            call(r, "JSON.SET", key, "$", raw)

    def flush(self):
        for r in (self.old, self.new):
            r.flushall()


def keys_of(doc, limit=200000):
    """Key frequencies and parent->child key edges of a document."""
    freq, edges = {}, {}
    stack = [(None, doc)]
    n = 0
    while stack and n < limit:
        pk, v = stack.pop()
        n += 1
        if isinstance(v, dict):
            for k, c in v.items():
                freq[k] = freq.get(k, 0) + 1
                if pk is not None:
                    edges[(pk, k)] = edges.get((pk, k), 0) + 1
                stack.append((k, c))
        elif isinstance(v, list):
            for c in v[:300]:
                stack.append((pk, c))
    return freq, edges


IDENT = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")


def seg(k):
    return "." + k if IDENT.match(k) else "['%s']" % k.replace("'", "").replace("\\", "")


def descent_paths(doc):
    freq, edges = keys_of(doc)
    ks = [k for k, _ in sorted(freq.items(), key=lambda x: -x[1]) if "'" not in k and "\\" not in k and '"' not in k][:4]
    es = [e for e, _ in sorted(edges.items(), key=lambda x: -x[1]) if all("'" not in x and "\\" not in x and '"' not in x for x in e)][:3]
    top = [k for k in (doc.keys() if isinstance(doc, dict) else []) if IDENT.match(k)][:2]
    paths = ["$..*", "$..[0]", "$..[1]", "$..[-1]", "$..[99999]", "$..[*]", "$..[0][0]", "$..[0:2]", "$..[0,1]", "$..[*][*]",
             "$..nokey_zz", "$..nokey_zz.x", "$..[*].nokey_zz", "$..*.nokey_zz", "$..[0].nokey_zz", "$..*..*", "$..[*]..[0]"]
    for k in ks:
        s = seg(k)
        paths += ["$.." + k if IDENT.match(k) else "$..['%s']" % k, "$..['%s']" % k, "$..[?(@%s)]" % s,
                  "$..[?(@%s>1)]" % s, "$..[?(@%s=='a')]" % s, "$..%s[0]" % k if IDENT.match(k) else "$..['%s'][0]" % k,
                  "$..%s[*]" % k if IDENT.match(k) else "$..['%s'][*]" % k, "$..%s[-1]" % k if IDENT.match(k) else "$..['%s'][-1]" % k,
                  "$..[*]%s" % s, "$..[0]%s" % s, "$..*%s" % s, "$[*]..%s" % k if IDENT.match(k) else "$[*]..['%s']" % k,
                  "..%s" % k if IDENT.match(k) else "..['%s']" % k, "$..%s..%s" % (k, k) if IDENT.match(k) else "$..['%s']..['%s']" % (k, k),
                  "$..['%s','nokey_zz']" % k]
    for a, b in es:
        if IDENT.match(a) and IDENT.match(b):
            paths += ["$..%s.%s" % (a, b), "$..%s[*].%s" % (a, b), "$..%s..%s" % (a, b), "$..%s%s" % (a, seg(b))]
    for t in top:
        paths += ["$.%s..*" % t, "$.%s..[0]" % t, "$.%s[0]..*" % t, "$.%s..[*]" % t]
        for k in ks[:2]:
            if IDENT.match(k):
                paths += ["$.%s..%s" % (t, k), "$.%s[0]..%s" % (t, k), "$.%s[*]..%s" % (t, k)]
    seen, res = set(), []
    for p in paths:
        if p not in seen:
            seen.add(p)
            res.append(p)
    return res, ks


READ_CMDS = ("JSON.GET", "JSON.TYPE", "JSON.ARRLEN", "JSON.OBJLEN", "JSON.STRLEN", "JSON.OBJKEYS")


def write_cmds(ks):
    k = ks[0] if ks else "a"
    ks2 = ks[1] if len(ks) > 1 else "b"
    ps = []
    for q in ("$..%s" % k if IDENT.match(k) else "$..['%s']" % k, "$..[0]", "$..*", "$..[*]", "$..nokey_zz", "$..%s" % ks2 if IDENT.match(ks2) else "$..['%s']" % ks2):
        ps.append(("JSON.SET", q, "1"))
        ps.append(("JSON.SET", q, '"str"'))
        ps.append(("JSON.SET", q, "1", "NX"))
        ps.append(("JSON.SET", q, "[1,2]", "XX"))
        ps.append(("JSON.DEL", q))
        ps.append(("JSON.FORGET", q))
        ps.append(("JSON.NUMINCRBY", q, "1"))
        ps.append(("JSON.NUMMULTBY", q, "2"))
        ps.append(("JSON.STRAPPEND", q, '"x"'))
        ps.append(("JSON.ARRAPPEND", q, "1"))
        ps.append(("JSON.ARRPOP", q))
        ps.append(("JSON.ARRTRIM", q, "0", "1"))
        ps.append(("JSON.ARRINSERT", q, "0", "5"))
        ps.append(("JSON.CLEAR", q))
        ps.append(("JSON.TOGGLE", q))
    return ps


def phase_datasets(ck, names):
    out("## Per-file bench ops and extra descent cases")
    for name in names:
        raw = open(os.path.join(DATA, name + ".json"), "rb").read()
        doc = json.loads(raw)
        size, ops = bench_v2.build_ops(raw)
        before = len(ck.failures)
        n0 = ck.count
        mkeys = ["m%d" % i for i in range(10)]
        dirty = True
        for op in ops:
            argv0 = op["argv"]
            cmdname = argv0[0]
            if dirty:
                ck.flush()
                ck.load("doc", raw)
                for k in mkeys:
                    ck.load(k, raw)
                dirty = False
            argv = []
            for x in argv0:
                if x == bench_v2.KEY:
                    argv.append("doc")
                elif x == bench_v2.MKEYS:
                    argv.extend(mkeys)
                else:
                    argv.append(x)
            ck.both(*argv, label="%s op %s" % (name, op["id"]))
            if cmdname.upper() in ("JSON.SET", "JSON.DEL", "JSON.NUMINCRBY", "JSON.NUMMULTBY", "JSON.STRAPPEND",
                                   "JSON.ARRAPPEND", "JSON.ARRPOP", "JSON.TOGGLE", "JSON.CLEAR"):
                ck.both("JSON.GET", "doc", "$", label="%s post-state of %s" % (name, op["id"]))
                dirty = True
        # descent reads
        ck.flush()
        ck.load("doc", raw)
        paths, ks = descent_paths(doc)
        for p in paths:
            for c in READ_CMDS:
                ck.both(c, "doc", p, label="%s read" % name)
            ck.both("JSON.GET", "doc", p, "$..*", label="%s multi-path" % name)
        ck.both("JSON.MGET", "doc", "doc", "$..*", label="%s mget" % name)
        ck.both("JSON.GET", "doc", "INDENT", "  ", "NEWLINE", "\n", "SPACE", " ", "$..*", label="%s format" % name)
        # descent writes, each on a fresh copy; the whole document is compared after
        for w in write_cmds(ks):
            ck.flush()
            ck.load("doc", raw)
            argv = (w[0], "doc") + w[1:]
            if ck.both(*argv, label="%s write" % name):
                ck.both("JSON.GET", "doc", "$", label="%s post-state of %s" % (name, " ".join(w)))
        out("%-22s %6d bytes  %5d commands  %s" % (name, size, ck.count - n0, "ok" if len(ck.failures) == before else "FAIL"))


def phase_special(ck):
    out("")
    out("## Scalar roots, deep documents, removed members")
    before, n0 = len(ck.failures), ck.count
    for lit in ("5", '"s"', "null", "true", "1.5", "[]", "{}", "[1,2,3]", '{"a":1}', "[[]]", '[{"a":[]}]'):
        ck.flush()
        ck.load("k", lit)
        for p in ("$..a", "$..*", "$..[0]", "$..[*]", "$..a.b", "$..[0].a", "$..[?(@.a)]", "..a", "$..a..b", "$.a..b"):
            for c in READ_CMDS:
                ck.both(c, "k", p, label="scalar root %s" % lit)
        for w in (("JSON.SET", "k", "$..a", "1"), ("JSON.DEL", "k", "$..a"), ("JSON.DEL", "k", "$..*"), ("JSON.SET", "k", "$..[0]", "9"),
                  ("JSON.NUMINCRBY", "k", "$..*", "1")):
            ck.load("k", lit)
            if ck.both(*w, label="scalar root %s write" % lit):
                ck.both("JSON.GET", "k", "$", label="scalar root %s post-state" % lit)
    for depth in (1, 2, 10, 60, 100, 126, 127, 128, 129, 200):
        for shape in ("obj", "arr", "mix"):
            if shape == "obj":
                s = '{"a":' * depth + "1" + "}" * depth
            elif shape == "arr":
                s = "[" * depth + "1" + "]" * depth
            else:
                s = "".join('{"a":[' if i % 2 == 0 else "[" for i in range(depth)) + "1" + "".join("]}" if i % 2 == 0 else "]" for i in reversed(range(depth)))
            ck.flush()
            ck.load("k", s)
            for p in ("$..a", "$..*", "$..[0]", "$..a.a", "$..[*]", "$..[-1]", "$..a[0]", "$..[0].a", "$..a..a", "$..[?(@.a)]"):
                for c in ("JSON.GET", "JSON.TYPE", "JSON.ARRLEN"):
                    ck.both(c, "k", p, label="deep %s %d" % (shape, depth))
            for w in (("JSON.SET", "k", "$..a", "2"), ("JSON.DEL", "k", "$..a"), ("JSON.DEL", "k", "$..[0]"), ("JSON.CLEAR", "k", "$..*")):
                ck.load("k", s)
                if ck.both(*w, label="deep %s %d write" % (shape, depth)):
                    ck.both("JSON.GET", "k", "$", label="deep %s %d post-state" % (shape, depth))
    # Removed members: delete some members of a big object, then descend.
    big = json.dumps({"k%d" % i: {"a": i, "b": [i, {"a": "x"}]} for i in range(400)})
    ck.flush()
    ck.load("k", big)
    for i in range(0, 400, 3):
        ck.both("JSON.DEL", "k", "$.k%d" % i, label="removed members del")
    for p in ("$..a", "$..*", "$..b[1].a", "$..[1]", "$..[*]", "$.k1..a", "$..k2.a", "$..k3"):
        for c in READ_CMDS:
            ck.both(c, "k", p, label="removed members read")
    out("special cases: %d commands  %s" % (ck.count - n0, "ok" if len(ck.failures) == before else "FAIL"))


def rand_val(rnd, depth, keys):
    r = rnd.random()
    if depth <= 0 or r < 0.30:
        return rnd.choice([1, 2, -3, 1.5, "s", "a longer string than fifteen bytes", None, True, False, 0, 123456789012, "x"])
    if r < 0.55:
        n = rnd.randrange(0, 6)
        kind = rnd.random()
        if kind < 0.3:
            return [rnd.randrange(-5, 300) for _ in range(n)]
        if kind < 0.4:
            return [rnd.choice(["a", "b", "cc"]) for _ in range(n)]
        if kind < 0.5:
            return [round(rnd.random() * 10, 2) for _ in range(n)]
        return [rand_val(rnd, depth - 1, keys) for _ in range(n)]
    n = rnd.randrange(0, 7)
    return {rnd.choice(keys): rand_val(rnd, depth - 1, keys) for _ in range(n)}


def rand_path(rnd, keys):
    parts = ["$"]
    n = rnd.randrange(1, 5)
    descended = 0
    for _ in range(n):
        r = rnd.random()
        if r < 0.45 and descended < 2:
            descended += 1
            sel = rnd.choice(["key", "key", "key", "idx", "wild", "wild2", "filter", "slice", "union"])
            if sel == "key":
                parts.append(".." + rnd.choice(keys + ["nokey"]))
            elif sel == "idx":
                parts.append("..[%d]" % rnd.choice([0, 1, 2, -1, -2, 7]))
            elif sel == "wild":
                parts.append("..*")
            elif sel == "wild2":
                parts.append("..[*]")
            elif sel == "filter":
                parts.append("..[?(@.%s)]" % rnd.choice(keys))
            elif sel == "slice":
                parts.append("..[0:2]")
            else:
                parts.append("..[0,1]")
        elif r < 0.7:
            parts.append("." + rnd.choice(keys + ["nokey"]))
        elif r < 0.85:
            parts.append("[%d]" % rnd.choice([0, 1, -1, 3]))
        else:
            parts.append("[*]")
    return "".join(parts)


def phase_random(ck, caps_label, rnd):
    before, n0 = len(ck.failures), ck.count
    keys = ["a", "b", "c", "d", "e"]
    for i in range(RANDOM_DOCS):
        doc = rand_val(rnd, rnd.choice([3, 5, 7, 9]), keys)
        if rnd.random() < 0.3:
            doc = {"a": doc, "b": [doc, doc], "c": {"a": doc}}
        raw = json.dumps(doc)
        ck.flush()
        ck.load("k", raw)
        for _ in range(12):
            p = rand_path(rnd, keys)
            for c in ("JSON.GET", "JSON.TYPE", "JSON.ARRLEN", "JSON.OBJLEN"):
                ck.both(c, "k", p, label="random[%s] doc %d" % (caps_label, i))
        for _ in range(3):
            p = rand_path(rnd, keys)
            w = rnd.choice([("JSON.SET", "k", p, rnd.choice(["1", '"z"', "[1,2]", '{"q":1}'])),
                            ("JSON.DEL", "k", p),
                            ("JSON.NUMINCRBY", "k", p, "1"),
                            ("JSON.ARRAPPEND", "k", p, "7"),
                            ("JSON.CLEAR", "k", p),
                            ("JSON.TOGGLE", "k", p),
                            ("JSON.STRAPPEND", "k", p, '"x"')])
            ck.load("k", raw)
            if ck.both(*w, label="random[%s] doc %d write" % (caps_label, i)):
                ck.both("JSON.GET", "k", "$", label="random[%s] doc %d post-state of %s" % (caps_label, i, " ".join(w)))
    out("random[%s]: %d docs, %d commands  %s" % (caps_label, RANDOM_DOCS, ck.count - n0, "ok" if len(ck.failures) == before else "FAIL"))


def main():
    for f in (OLD_SERVER, NEW_SERVER):
        if not os.path.exists(f):
            print("missing", f)
            return 2
    old, new = Srv("old", OLD_SERVER), Srv("new", NEW_SERVER)
    ck = None
    try:
        ro, rn = old.start(), new.start()
        ck = Checker(ro, rn)
        out("# Smoke: c-builtin (original) vs c-fast (json-builtin-fast-descent)")
        out("")
        out("old server: %s" % OLD_SERVER)
        out("new server: %s" % NEW_SERVER)
        out("seed: %d" % SEED)
        out("")
        names = sorted(os.path.basename(p)[:-5] for p in glob.glob(os.path.join(DATA, "*.json")))
        out("datasets: %d" % len(names))
        out("")
        phase_datasets(ck, names)
        phase_special(ck)
        out("")
        out("## Random documents and paths")
        rnd = random.Random(SEED)
        phase_random(ck, "default caps", rnd)
        for r in (ro, rn):
            for opt, val in (("json.max-packed-bytes", "64"), ("json.max-packed-entries", "3")):
                res = call(r, "CONFIG", "SET", opt, val)
                if res != b"OK" and res != "OK" and res is not True:
                    ck.failures.append("CONFIG SET %s failed: %r" % (opt, res))
        phase_random(ck, "small caps (spine form)", rnd)
        # The datasets again in spine form, reads only.
        out("")
        out("## Datasets again with small caps (spine form)")
        for name in names:
            raw = open(os.path.join(DATA, name + ".json"), "rb").read()
            doc = json.loads(raw)
            ck.flush()
            ck.load("doc", raw)
            n0, b0 = ck.count, len(ck.failures)
            paths, ks = descent_paths(doc)
            for p in paths:
                ck.both("JSON.GET", "doc", p, label="%s spine read" % name)
                ck.both("JSON.TYPE", "doc", p, label="%s spine read" % name)
            for w in write_cmds(ks)[:30]:
                ck.flush()
                ck.load("doc", raw)
                if ck.both(w[0], "doc", *w[1:], label="%s spine write" % name):
                    ck.both("JSON.GET", "doc", "$", label="%s spine post-state" % name)
            out("%-22s %5d commands  %s" % (name, ck.count - n0, "ok" if len(ck.failures) == b0 else "FAIL"))
        for p, srv in ((ro, old), (rn, new)):
            if srv.proc.poll() is not None:
                ck.failures.append("%s server died" % srv.name)
    finally:
        old.stop()
        new.stop()
    out("")
    if ck is None or ck.failures:
        out("## FAILURES (%d)" % len(ck.failures if ck else []))
        for f in (ck.failures if ck else [])[:60]:
            out("  " + f)
        out("")
        out("SMOKE FAILED")
        return 1
    out("SMOKE PASSED: %d commands, every reply equal." % ck.count)
    with open(PASS_FILE, "w") as f:
        f.write(LOG.getvalue())
    print("wrote", PASS_FILE)
    return 0


if __name__ == "__main__":
    sys.exit(main())
