#!/usr/bin/env python3
"""What a fork costs after a command, with a large image: fork-cost.py DATA NAME=SNOWGLOB NAME=SNOWGLOB [--rounds N] [--image IMAGE]

DATA: a directory whose `blobs` hold the image (from `snowglob pull IMAGE --data DATA`), so nothing is fetched. Issue #174: a fork after a
command took about 510 ms with a 1.6 GB Debian image and 19 ms with Alpine. Each round starts every program anew, in turn; who begins
alternates. In each: a session runs a command, then is forked; `light` after a command that changes a few files (a fork point that keeps its
files as they are), `heavy` after one that leaves 5,000 new files (more than the 4,096 changed inodes after which a fork point is sealed
whole). Every copy is checked: it sees what its parent wrote, what it writes itself is seen neither by its parent nor by the copy before it,
and the parent does not see the copy's. Prints p50 and p99 in ms for each case over all rounds, and against the first NAME the ratio of the
p50 of each round: geometric mean and 95% interval (Student's t, on logarithms). Say what else ran on the machine."""
import argparse, http.client, json, math, os, re, shutil, statistics, subprocess, sys, tempfile, time

a = argparse.ArgumentParser()
a.add_argument("data"), a.add_argument("bin", nargs="+"), a.add_argument("--rounds", type=int, default=5)
a.add_argument("--image", default="python:3.12-bookworm", help="as in DATA"), a.add_argument("--forks", type=int, default=20)
a.add_argument("--port", type=int, default=18941)
a = a.parse_args()
HEAVY = "mkdir -p /work/many && cd /work/many && for i in $(seq 5000); do : > f$i; done && ls | wc -l"
got = {}


def one(name, snowglob, n):
    d = tempfile.mkdtemp(prefix="forkcost-", dir=os.path.dirname(os.path.abspath(a.data)))
    subprocess.run(["cp", "-rl", os.path.join(a.data, "blobs"), d + "/blobs"], check=True)
    key = subprocess.run([snowglob, "keys", "add", "cost", "--data", d], capture_output=True, text=True, check=True).stdout
    key = re.search(r"(?:sg|mote)_\w+", key)[0]
    s = subprocess.Popen([snowglob, "serve", "--image", a.image, "--listen", f"127.0.0.1:{a.port}", "--data", d],
                         stdout=subprocess.DEVNULL, stderr=open(d + "/err", "w"))
    c = http.client.HTTPConnection("127.0.0.1", a.port, timeout=300)

    def call(method, path, body=None):
        t = time.perf_counter()
        c.request(method, "/v1/sessions" + path, None if body is None else json.dumps(body),
                  {"Authorization": "Bearer " + key, "Content-Type": "application/json"})
        r = c.getresponse()
        b = json.loads(r.read() or b"{}")
        return r.status, b, (time.perf_counter() - t) * 1000

    def run(sid, command, want=None):
        st, b, _ = call("POST", f"/{sid}/exec", {"command": command, "create_if_missing": True, "timeout_ms": 120000})
        if st != 200 or b["result"]["exit_code"] != 0 or (want is not None and b["result"]["output"].strip() != want):
            sys.exit(f"{name} {sid} {command!r}: {st} {b}")
        return b["result"]["output"].strip()

    try:
        for _ in range(900):
            try:
                # 503: the image is still being prepared.
                if call("POST", "/warm/exec", {"command": "true", "create_if_missing": True})[0] == 200:
                    break
            except (ConnectionError, http.client.HTTPException):
                c.close()
            time.sleep(0.2)
        else:
            sys.exit(f"{name} does not start: " + open(d + "/err").read()[-500:])
        for case, command, want in [("light", "echo one > /work/mark && python3 -c 'print(6*7)'", "42"), ("heavy", HEAVY, "5000")]:
            parent = f"p{case}"
            run(parent, command, want)
            for i in range(a.forks):
                child = f"{case}{i}"
                st, b, ms = call("POST", f"/{parent}/fork", {"session_id": child})
                if st != 200:
                    sys.exit(f"{name} fork: {st} {b}")
                got.setdefault((case, name), [[] for _ in range(a.rounds)])[n].append(ms)
                # What the parent wrote is there, the copy's own write is its own, and nobody else's is.
                run(child, "cat /work/mark 2>/dev/null; ls /work/many 2>/dev/null | wc -l; cat /work/mine 2>/dev/null; true",
                    "one\n0" if case == "light" else "5000")
                run(child, f"echo {child} > /work/mine")
                run(child, "cat /work/mine", child)
                run(parent, "cat /work/mine 2>/dev/null || echo none", "none")
                if i:
                    run(f"{case}{i - 1}", "cat /work/mine", f"{case}{i - 1}")
                    call("DELETE", f"/{case}{i - 1}")
                # The parent goes on: the next fork point differs from this one.
                run(parent, f"echo {i} > /work/turn")
    finally:
        s.terminate(), s.wait(), shutil.rmtree(d)


bins = [b.split("=", 1) for b in a.bin]
for n in range(a.rounds):
    for name, snowglob in bins[n % len(bins):] + bins[:n % len(bins)]:
        one(name, snowglob, n)
T95 = [0, 12.706, 4.303, 3.182, 2.776, 2.571, 2.447, 2.365, 2.306, 2.262, 2.228, 2.201, 2.179, 2.160, 2.145]
for case, name in sorted(got, key=lambda k: (k[0], [b[0] for b in bins].index(k[1]))):
    rounds = got[case, name]
    v = sorted(x for r in rounds for x in r)
    l = [math.log(statistics.median(r) / statistics.median(f)) for r, f in zip(rounds, got[case, bins[0][0]])]
    m, e = statistics.mean(l), T95[min(len(l), len(T95)) - 1] * statistics.stdev(l) / len(l) ** .5 if len(l) > 1 else math.inf
    ratio = f"  {math.exp(m):.3f} ({math.exp(m - e):.3f} to {math.exp(min(m + e, 9)):.3f})" if name != bins[0][0] else ""
    print(f"{case:6} {name:8} n {len(v):4}  p50 {statistics.median(v):8.2f}  p99 {v[min(len(v) - 1, len(v) * 99 // 100)]:8.2f}{ratio}")
