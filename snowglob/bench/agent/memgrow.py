#!/usr/bin/env python3
"""memgrow.py BACKEND [-n 5] [--what go|files|procs]: the same work again and again in one sandbox. Does its memory come back?"""
import argparse, fcntl, os, threading, time

os.environ["BENCH_ROOT"] = "tools"
import agentbench, real as X
from tools_sessions import GO

WHAT = {
    "go": GO + "rm -rf /root/.cache/go-build /tmp/app; go build -o /tmp/app ./cmd/app; echo $?; rm -rf /root/.cache/go-build /tmp/app /tmp/go-build*",
    "files": "for i in 1 2 3 4; do dd if=/dev/zero of=/tmp/f$i bs=1M count=100 2>/dev/null; done; rm /tmp/f?; echo 0",
    "anon": "for i in 1 2 3 4; do python3 -c 'x = bytearray(b\"x\") * (100 << 20)'; done; echo 0",
    "mapped": "python3 -c 'import mmap, os\nfor i in range(4):\n f = open(\"/tmp/m\", \"w+b\"); f.truncate(100 << 20); m = mmap.mmap(f.fileno(), 0); m[:] = b\"x\" * len(m); m.close(); f.close(); os.unlink(\"/tmp/m\")'; echo 0",
    "procs": "i=0; while [ $i -lt 1000 ]; do /bin/true; i=$((i+1)); done; echo 0",
}
p = argparse.ArgumentParser()
p.add_argument("backend")
p.add_argument("-n", type=int, default=5)
p.add_argument("--what", default="go,files,anon,mapped,procs")
o = p.parse_args()
lock = open("/tmp/agentbench.lock", "w")
fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
agentbench.reset()
a = X.Adapter(o.backend, "/tmp/memgrow.log")
for w in o.what.split(","):
    a("create", session=w)
    m, t = [a("stats")["memory_bytes"] >> 20], time.perf_counter()
    for _ in range(o.n):
        peak, stop = [], threading.Event()

        def watch():
            while not stop.wait(.1):
                x = a("stats")
                peak.append((x["memory_bytes"] >> 20, x.get("live_bytes", 0) >> 20))
        th = threading.Thread(target=watch)
        th.start()
        r = a("exec", session=w, command=WHAT[w], timeout_s=300)
        assert r["output"].strip() == "0", r
        stop.set()
        th.join()
        x = a("stats")
        m.append(x["memory_bytes"] >> 20)
        print(f"  {w}: at its peak {max(p[0] for p in peak)} MiB, of it live guest pages {max(p[1] for p in peak)}; afterwards {m[-1]}, live {x.get('live_bytes', 0) >> 20}, ever touched {x.get('touched_bytes', 0) >> 20}", flush=True)
        if m[-1] > 9000:
            break
    a("destroy", session=w)
    time.sleep(1)
    print(f"{w}: MiB at the start {m[0]}, after each round {m[1:]}, sandbox destroyed {a('stats')['memory_bytes'] >> 20}; {time.perf_counter() - t:.0f} s", flush=True)
a.close()
