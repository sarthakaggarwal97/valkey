"""Known crash, hang and protocol cases on a valkey-json build and on Built-in JSON."""
import bench, socket, sys
J = "/dev/shm/jw"
CASES = [
 ("out-of-range number then increment (issue 105)", [["JSON.SET", "k", "$", "{\"a\":1.8e308}"], ["JSON.NUMINCRBY", "k", "$.a", "1"]]),
 ("subnormal number then JSON.RESP (issue 105)", [["JSON.SET", "k", "$", "[5e-324]"], ["JSON.RESP", "k"]]),
 ("JSON.DEL of several values, a name has ~ (issue 104)", [["JSON.SET", "k", "$", "{\"a~b\":1,\"c\":2}"], ["JSON.DEL", "k", "$.*"]]),
 ("JSON.MSET naming one key twice (issue 106)", [["JSON.SET", "k", "$", "{\"a\":{\"b\":1}}"], ["JSON.MSET", "k", "$.a", "1", "k", "$.a.b", "2"]]),
 ("slice step 2147483648", [["JSON.SET", "k", "$", "[1,2,3]"], ["JSON.GET", "k", "$[0:3:2147483648]"]]),
 ("JSON.RESP, legacy path matching several values", [["JSON.SET", "k", "$", "{\"a\":1,\"b\":2}"], ["JSON.RESP", "k", ".*"], ["PING"]]),
 ("ARRAPPEND through .. on nested arrays", [["JSON.SET", "k", "$", "{\"a\":[{\"a\":[1]}]}"], ["JSON.ARRAPPEND", "k", "$..a", "9"], ["JSON.GET", "k"]]),
 ("CLEAR through .. on nested containers", [["JSON.SET", "k", "$", "{\"a\":{\"a\":{\"a\":[1,2]}}}"], ["JSON.CLEAR", "k", "$..a"], ["JSON.GET", "k"]]),
 ("DEL through .. on nested containers", [["JSON.SET", "k", "$", "{\"a\":{\"a\":{\"a\":[1,2]}},\"b\":{\"a\":1}}"], ["JSON.DEL", "k", "$..a"], ["JSON.GET", "k"]]),
 ("MERGE through .. on nested containers", [["JSON.SET", "k", "$", "{\"a\":{\"a\":{\"x\":1}}}"], ["JSON.MERGE", "k", "$..a", "{\"y\":2}"], ["JSON.GET", "k"]]),
]
def show(x):
    if isinstance(x, bytes): return x.decode("utf-8", "backslashreplace")
    if isinstance(x, list): return "[" + ", ".join(show(i) for i in x) + "]"
    return str(x)
def run(server, module):
    out = []
    for name, cmds in CASES:
        srv = bench.Server(server, module, None)
        srv.c.s.settimeout(6)
        res = []
        try:
            for cmd in cmds:
                try:
                    res.append(show(srv.c.cmd(*cmd))[:60])
                except RuntimeError as e:
                    res.append("ERR " + str(e)[:50])
                except socket.timeout:
                    res.append("NO REPLY IN 6 s"); break
                except (ConnectionError, OSError, EOFError):
                    res.append("SERVER CRASHED"); break
        finally:
            try: srv.p.kill()
            except Exception: pass
        out.append(res)
    return out
tags = sys.argv[1:]
R = {t: run(J + "/ref/src/valkey-server", J + "/vj/libjson-%s.so" % t) for t in tags}
R["built-in"] = run(J + "/fd-fast/src/valkey-server", None)
for i, (name, cmds) in enumerate(CASES):
    print("## " + name)
    for t in list(tags) + ["built-in"]:
        print("   %-9s %s" % (t, "  |  ".join(R[t][i])))
