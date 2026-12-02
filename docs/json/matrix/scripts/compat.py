"""The same commands on valkey-json and on Built-in JSON: the replies for each deliberate behaviour change."""
import bench, sys
J = "/dev/shm/jw"
CASES = [
 ("increment a decimal", [["JSON.SET", "k", "$", "{\"a\":1.1}"], ["JSON.NUMINCRBY", "k", "$.a", "1"], ["JSON.GET", "k"]]),
 ("float result that is whole", [["JSON.SET", "k", "$", "{\"a\":1.5}"], ["JSON.NUMINCRBY", "k", "$.a", "1.5"], ["JSON.GET", "k"]]),
 ("multiply a whole float", [["JSON.SET", "k", "$", "{\"a\":2.0}"], ["JSON.NUMMULTBY", "k", "$.a", "3"], ["JSON.GET", "k"]]),
 ("multiply integers past 2^53", [["JSON.SET", "k", "$", "{\"a\":9007199254740993}"], ["JSON.NUMMULTBY", "k", "$.a", "3"], ["JSON.GET", "k"]]),
 ("0.1 + 0.2", [["JSON.SET", "k", "$", "{\"a\":0.1}"], ["JSON.NUMINCRBY", "k", "$.a", "0.2"], ["JSON.GET", "k"]]),
 ("write through $..a on nested a", [["JSON.SET", "k", "$", "{\"a\":{\"a\":1}}"], ["JSON.SET", "k", "$..a", "{\"a\":2}"], ["JSON.GET", "k"]]),
 ("name with ~1", [["JSON.SET", "k", "$", "{}"], ["JSON.SET", "k", "$.b~1c", "1"], ["JSON.GET", "k"]]),
 ("name with /", [["JSON.SET", "k", "$", "{}"], ["JSON.SET", "k", "$[\"x/y\"]", "1"], ["JSON.GET", "k"]]),
 ("multi-match increment that overflows on the second", [["JSON.SET", "k", "$", "{\"a\":[1,1.7e308]}"], ["JSON.NUMINCRBY", "k", "$.a[*]", "1e308"], ["JSON.GET", "k"]]),
 ("multi-match multiply that overflows on the second", [["JSON.SET", "k", "$", "{\"a\":[2,1e308]}"], ["JSON.NUMMULTBY", "k", "$.a[*]", "10"], ["JSON.GET", "k"]]),
 ("invalid UTF-8 in a string", [["JSON.SET", "k", "$", b"{\"a\":\"\xff\"}"], ["JSON.GET", "k"]]),
 ("number too large for a double", [["JSON.SET", "k", "$", "{\"a\":1.8e308}"], ["JSON.GET", "k"]]),
 ("removed debug subcommand", [["JSON.DEBUG", "KEYTABLE-CHECK"]]),
]
def show(x):
    if isinstance(x, bytes): return x.decode("utf-8", "backslashreplace")
    if isinstance(x, list): return "[" + ", ".join(show(i) for i in x) + "]"
    return str(x)
def run(tag, server, module):
    out = {}
    srv = bench.Server(server, module, None)
    for name, cmds in CASES:
        res = []
        for cmd in cmds:
            try:
                if srv.p.poll() is not None: raise ConnectionError("server gone")
                r = srv.c.cmd(*cmd)
                res.append(show(r))
            except RuntimeError as e:
                res.append("ERR " + str(e)[:90])
            except (ConnectionError, OSError, EOFError) as e:
                res.append("SERVER CRASHED")
                try: srv.stop()
                except Exception: pass
                srv = bench.Server(server, module, None)
                break
        out[name] = res
        try: srv.c.cmd("FLUSHALL")
        except Exception: pass
    srv.stop()
    return out
a = run("vj", J + "/ref/src/valkey-server", J + "/vj/libjson-" + (sys.argv[1] if len(sys.argv) > 1 else "stock") + ".so")
b = run("bi", J + "/fd-fast/src/valkey-server", None)
for name, cmds in CASES:
    print("## " + name)
    for i, cmd in enumerate(cmds):
        c = " ".join(show(x) for x in cmd)
        ra = a[name][i] if i < len(a[name]) else "-"; rb = b[name][i] if i < len(b[name]) else "-"
        mark = "" if ra == rb else "   <-- differs"
        print("  %-52s  vj: %-42s bi: %s%s" % (c[:52], ra[:42], rb[:60], mark))
