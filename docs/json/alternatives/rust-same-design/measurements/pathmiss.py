"""Server time of JSON.GET on one array element with the same path every call and with a different path every call."""
import random, sys
import bench
def stat(c):
    d = bench.info(c, "commandstats")
    k = [x for x in d if x.lower().startswith("cmdstat_json.get")][0]
    v = d[k]
    return float(v["usec_per_call"]) if isinstance(v, dict) else float(str(v).split("usec_per_call=")[1].split(",")[0])
def run(tag, server, module):
    srv = bench.Server(server, module, "62,63")
    try:
        c = srv.c
        c.cmd("JSON.SET", "big", ".", bench.gen("ints100k")[0])
        r = random.Random(1)
        out = []
        for name, path in (("same path", lambda: "$[50000]"), ("new path each call", lambda: "$[%d]" % r.randrange(100000))):
            for rnd in range(2):  # first round warms up
                c.cmd("CONFIG", "RESETSTAT")
                batch = []
                for i in range(200000):
                    batch.append(bench.Conn.enc("JSON.GET", "big", path()))
                    if len(batch) == 200:
                        e, s = c.pipeline(b"".join(batch), len(batch)); assert e == 0, s
                        batch = []
            out.append((name, stat(c)))
        print(tag, out, flush=True)
    finally:
        srv.stop()
J = "/dev/shm/jw"
run("C built-in", J + "/fd-fast/src/valkey-server", None)
run("Rust", J + "/ref/src/valkey-server", J + "/rs/libvalkey_json_rs_v3.so")
