#!/usr/bin/env python3
"""What a change costs whoever uses the server: exec-cost.py DATA NAME=SNOWGLOB NAME=SNOWGLOB [--rounds N]

DATA: a directory whose `blobs` hold the image (from `snowglob pull IMAGE --data DATA`), so nothing is fetched. Each round starts every program anew, in
turn, with the native engine and a log that is written; the order changes with every round. Each answer is checked. Prints p50 and p99 in ms
for each case, over all rounds, and against the first NAME the ratio of the p50 of each round: geometric mean and 95% interval (Student's t, on logarithms).
Run it on a quiet machine. A program from before the JIT was removed needs SNOWGLOB_ENGINE=native."""
import argparse, http.client, json, math, os, re, shutil, statistics, subprocess, sys, tempfile, time
a = argparse.ArgumentParser(); a.add_argument("data"); a.add_argument("bin", nargs="+"); a.add_argument("--rounds", type=int, default=5)
a.add_argument("--image", default="python:3.12-alpine", help="as in DATA"); a.add_argument("--port", type=int, default=18931); a = a.parse_args()
FILES = "import os\nfor i in range(3000): open(\"n%d\" % i, \"w\").close()\nprint(len(os.listdir(\".\")))\nfor i in range(3000): os.unlink(\"n%d\" % i)"
PAGES = "b = bytearray(48 << 20)\nfor i in range(0, len(b), 4096): b[i] = 1\nprint(sum(b))"
got = {}
def one(name, snowglob, n):
    d = tempfile.mkdtemp(prefix="cost-", dir=os.path.dirname(os.path.abspath(a.data)))
    subprocess.run(["cp", "-rl", os.path.join(a.data, "blobs"), d + "/blobs"], check=True)
    key = subprocess.run([snowglob, "keys", "add", "cost", "--data", d], capture_output=True, text=True, check=True).stdout
    key = re.search(r"(?:sg|mote)_\w+", key)[0]
    s = subprocess.Popen([snowglob, "serve", "--image", a.image, "--listen", f"127.0.0.1:{a.port}", "--data", d], stdout=subprocess.DEVNULL, stderr=open(d + "/err", "w"))
    c = http.client.HTTPConnection("127.0.0.1", a.port, timeout=120)
    def call(path, body):
        t = time.perf_counter()
        c.request("POST", "/v1/sessions" + path, json.dumps(body), {"Authorization": "Bearer " + key, "Content-Type": "application/json"})
        r = c.getresponse(); b = json.loads(r.read())
        return r.status, b, (time.perf_counter() - t) * 1000
    def run(case, sid, command, want):
        st, b, ms = call(f"/{sid}/exec", {"command": command, "create_if_missing": True, "timeout_ms": 60000})
        if st != 200 or b["result"]["output"].strip() != want: sys.exit(f"{name} {case}: {st} {b}")
        if case: got.setdefault((case, name), [[] for _ in range(a.rounds)])[n].append(ms)
    try:
        for i in range(600):
            try:
                # 503: the image is still being prepared.
                if call("/warm/exec", {"command": "true", "create_if_missing": True})[0] == 200: break
            except (ConnectionError, http.client.HTTPException): c.close()
            time.sleep(0.2)
        else: sys.exit(f"{name} does not start: " + open(d + "/err").read()[-500:])
        for i in range(20): run(None, "warm", "echo hi", "hi")
        for i in range(200): run("echo", "warm", "echo hi", "hi")
        run(None, "files", f"python3 -c '{FILES}'", "3000")
        for i in range(12): run("3000 files", "files", f"python3 -c '{FILES}'", "3000")
        for i in range(12): run("48 MiB", "pages", f"python3 -c '{PAGES}'", str(12288))
        for i in range(60):
            st, b, ms = call("/files/fork", {"session_id": f"c{i}"})
            if st != 200: sys.exit(f"{name} fork: {st} {b}")
            got.setdefault(("fork", name), [[] for _ in range(a.rounds)])[n].append(ms)
            run("first echo of a copy", f"c{i}", "echo hi", "hi")
    finally:
        s.terminate(); s.wait(); shutil.rmtree(d)
bins = [b.split("=", 1) for b in a.bin]
for n in range(a.rounds):
    for name, snowglob in bins[n % len(bins):] + bins[:n % len(bins)]: one(name, snowglob, n)
T95 = [0, 12.706, 4.303, 3.182, 2.776, 2.571, 2.447, 2.365, 2.306, 2.262, 2.228, 2.201, 2.179, 2.160, 2.145]
for case, name in sorted(got, key=lambda k: (k[0], [b[0] for b in bins].index(k[1]))):
    rounds = got[case, name]; v = sorted(x for r in rounds for x in r)
    l = [math.log(statistics.median(r) / statistics.median(f)) for r, f in zip(rounds, got[case, bins[0][0]])]
    m, e = statistics.mean(l), T95[min(len(l), len(T95)) - 1] * statistics.stdev(l) / len(l) ** .5 if len(l) > 1 else math.inf
    ratio = f"  {math.exp(m):.3f} ({math.exp(m - e):.3f} to {math.exp(min(m + e, 9)):.3f})" if name != bins[0][0] else ""
    print(f"{case:22} {name:8} n {len(v):5}  p50 {statistics.median(v):8.3f}  p99 {v[min(len(v) - 1, len(v) * 99 // 100)]:8.3f}{ratio}")
