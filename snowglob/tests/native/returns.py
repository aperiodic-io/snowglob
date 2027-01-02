#!/usr/bin/env python3
"""returns.py BIN DATA PORT [CPUS [ROUNDS]]: what a client of the server waits for after going back.
A service that keeps MB of memory answers a connection: as usual, after the checkout of a branch, and after an undo.
Each answer is checked: it must show the state of the snapshot. Prints medians and the 9th of 10, ms."""
import atexit, http.client, json, os, re, socket, subprocess, sys, time
B, D, P = sys.argv[1:4]
CPUS, N = (sys.argv + ["4", "30"][len(sys.argv) - 4:])[4:6]
N, PAUSE = int(N), 0.03
K = open(D + "/key").read() if os.path.exists(D + "/key") else ""
x = None
def c(m, p, b=None):
    global x
    x = x or http.client.HTTPConnection("127.0.0.1:" + P, timeout=60)
    x.request(m, "/v1" + p, json.dumps(b or {}), {"Authorization": "Bearer " + K})
    return json.loads(x.getresponse().read())
log = open(D + "/err", "w")
s = subprocess.Popen([B, "serve", "--engine", "native", "--rps", "100000", "--cpus", CPUS, "--image", "python:3.12-alpine", "--listen", "127.0.0.1:" + P, "--data", D], stdout=log, stderr=log)
atexit.register(lambda: (s.terminate(), s.wait()))
for _ in range(400):
    if s.poll() is not None: sys.exit("WRONG the server ended: " + open(D + "/err").read()[-300:])
    try:
        # The key is made at the first start; stdout is a file, so it is in the data directory, not in the log.
        if not K and os.path.exists(D + "/initial-keys") and (m := re.search(r"API key: (\S+)", open(D + "/initial-keys").read())):
            K = m[1]
            open(D + "/key", "w").write(K)
        if c("GET", "/templates/default")["template"]["status"] == "ready": break
    except (OSError, http.client.HTTPException, KeyError): x = None
    time.sleep(0.2)
bad = 0
SERVICE = """import os,socket,sys,zlib
big=bytearray(os.urandom(int(sys.argv[1])<<20)); z=zlib.crc32(big[:65536]); n=41
l=socket.socket(); l.setsockopt(1,2,1); l.bind(("0.0.0.0",8000)); l.listen(8)
while True:
  c,_=l.accept()
  n+=1; big[5]^=255; c.sendall(b"%d %d\\n" % (n, zlib.crc32(big[:65536])!=z)); c.close()
"""
def ask(port, want):
    """The service counts its connections and changes a byte of what it holds: only the state of the snapshot gives 42 1."""
    global bad
    t = time.perf_counter()
    k = socket.create_connection(("127.0.0.1", port), timeout=20)
    got = b""
    while d := k.recv(100): got += d
    k.close()
    ms = (time.perf_counter() - t) * 1e3
    if want and got.decode().strip() != want:
        bad += 1
        if bad < 4: print("WRONG", got, "not", want)
    return ms
def show(what, v):
    v.sort()
    print(f"{what:<34} {v[len(v) // 2]:6.2f}  {v[len(v) * 9 // 10]:6.2f}", flush=True)
def timed(f):
    t = time.perf_counter(); f()
    return (time.perf_counter() - t) * 1e3
try:
    for mb in 1, 100:
        S = f"/sessions/s{mb}"
        c("DELETE", S)  # of a run before that was stopped
        r = c("POST", S + "/exec", {"command": f"cat > /s.py <<'X'\n{SERVICE}X\nsetsid python3 /s.py {mb} > /log 2>&1 &\nsleep 1", "create_if_missing": True, "timeout_ms": 20000})
        for _ in range(100):
            v = c("GET", S + "/services").get("services", [])
            if v: break
            time.sleep(0.1)
        if not v: sys.exit(f"WRONG no service: {r} {c('POST', S + '/exec', {'command': 'cat /log'})}")
        port = v[0]["tap_port"]
        c("POST", S + "/branch", {"name": "b"})
        rows = {k: [] for k in ("a command after an undo", "an answer as usual", "the checkout itself", "the first answer after it", "the undo itself", "the first answer after it ")}
        g, a, b, d, e, f = rows.values()
        go = lambda p, x={}: timed(lambda: c("POST", S + p, x))
        for i in range(N):
            go("/checkout", {"name": "b"})
            ask(port, "42 1")
            a.append(ask(port, "43 0"))
            time.sleep(PAUSE)
        for i in range(N):
            b.append(go("/checkout", {"name": "b"}))
            d.append(ask(port, "42 1"))
            time.sleep(PAUSE)
        go("/checkout", {"name": "b"})
        for i in range(N):
            # What an agent does: a command, a look at the result, undo.
            g.append(go("/exec", {"command": "echo $((i+1)) > /x"}))
            ask(port, "42 1")
            time.sleep(PAUSE)
            e.append(go("/undo"))
            f.append(ask(port, "42 1"))
            go("/checkout", {"name": "b"})
        print(f"{mb} MB held, {CPUS} CPUs, ms         median  9 of 10")
        for k, v in rows.items(): show("  " + k, v)
        c("DELETE", S)
finally:
    s.terminate(); s.wait()
bad += "panicked" in open(D + "/err").read()
print("WRONG" if bad else "ok", "returns:", bad, "wrong answers")
sys.exit(bad != 0)
