#!/usr/bin/env python3
"""density.py BACKEND... [-n 10,50,200] [--active 4] [--out DIR]: many sandboxes, nearly all waiting for their model.

One session starts a Python that has Django loaded. It is branched until there are N. Then: memory per idle sandbox, processor use when
all are idle, and the latency of a small command and a test module in a few active ones while the others wait. Backends as for real.py.
"""
import argparse, fcntl, json, os, threading, time
from concurrent.futures import ThreadPoolExecutor

import backends as B
import real as X

HOLD = "import sys; sys.path.insert(0, '/work'); import django; from django.conf import settings; settings.configure(); django.setup(); import django.db.models, django.forms, django.test; open('/tmp/up', 'w').write('up'); import time; time.sleep(1e6)"
TEST = "cd tests && python3 runtests.py --parallel 1 utils_tests.test_text 2>&1 | grep -c '^Ran [0-9]* tests'"  # the planted bug makes one of them fail
WORK = "echo '# x' >> django/utils/text.py; git commit -qam x; python3 -c 'import json, decimal; print(json.dumps(1))'"
LIGHT = "sed -n '480,500p' django/utils/text.py | wc -l"


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("backend", nargs="+")
    p.add_argument("-n", default="10,50,200")
    p.add_argument("--active", type=int, default=4)
    p.add_argument("--worked", action="store_true", help="every sandbox edits a file, commits and runs Python once before it waits; otherwise most are untouched copies")
    p.add_argument("--stop-mib", type=int, default=9000, help="make no more sandboxes above this")
    p.add_argument("--out", default=f"{X.HERE}/results/density")
    o = p.parse_args()
    lock = open("/tmp/agentbench.lock", "w")
    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    import agentbench
    agentbench.reset()
    os.makedirs(o.out, exist_ok=True)
    print("| backend | sandboxes | branch ms each | MiB per idle sandbox | CPU % of one core, all idle | light p50 / p99 ms | test module p50 / max ms | wrong |\n|" + "---|" * 8)
    for name in o.backend:
        a = X.Adapter(name, f"{o.out}/{X.base(name)}.log")
        out = {"backend": a.hello["name"], "host": X.host(), "rows": []}
        a("create", session="s0")
        zero = a("stats")["memory_bytes"]
        a("start", session="s0", name="hold", command=f'exec python3 -c "{HOLD}"')
        r = a("exec", session="s0", command="i=0; until [ -e /tmp/up ] || [ $i -gt 1500 ]; do sleep 0.02; i=$((i+1)); done; cat /tmp/up", timeout_s=60)
        assert r["output"] == "up", r
        have = ["s0"]
        for n in map(int, o.n.split(",")):
            t, made, full = time.perf_counter(), 0, False
            while len(have) < n and not full:
                new = [f"s{i}" for i in range(len(have), min(n, len(have) + 10))]
                a("branch", session="s0", to=new)
                if o.worked:
                    for s in new:
                        r = a("exec", session=s, command=WORK, timeout_s=60)
                        assert r["output"].strip() == "1", r
                have += new
                made += len(new)
                full = a("stats")["memory_bytes"] > o.stop_mib << 20
            each = (time.perf_counter() - t) * 1e3 / max(1, made)
            time.sleep(3)
            m, c, t = a("stats")["memory_bytes"], a("stats")["cpu_s"], time.perf_counter()
            time.sleep(8)
            idle = (a("stats")["cpu_s"] - c) / (time.perf_counter() - t) * 100
            light, test, wrong = [], [], []

            def work(s):
                for _ in range(3):
                    for cmd, to, want, k in ((LIGHT, light, "21", 8), (TEST, test, "1", 1)):
                        for _ in range(k):
                            time.sleep(.05)
                            t = time.perf_counter()
                            r = a("exec", session=s, command=cmd, timeout_s=120)
                            to.append((time.perf_counter() - t) * 1e3)
                            if r["output"].strip() != want:
                                wrong.append(r)
            step = max(1, len(have) // o.active)
            with ThreadPoolExecutor(o.active) as p:
                list(p.map(work, have[::step][:o.active]))
            row = {"n": len(have), "wanted": n, "branch_ms": each, "idle_bytes": (m - zero) / len(have), "idle_cpu": idle, "light": light, "test": test, "wrong": wrong[:3]}
            out["rows"].append(row)
            print(f"| {out['backend']} | {len(have)}{' (stopped: memory)' if full else ''} | {each:.1f} | {row['idle_bytes'] / 2**20:.1f} | {idle:.1f} | {X.q(light, 50):.1f} / {X.q(light, 99):.0f} | {X.q(test, 50):.0f} / {max(test):.0f} | {len(wrong)} |", flush=True)
            if full:
                break
        json.dump(out, open(f"{o.out}/{out['backend']}{'-worked' if o.worked else ''}.json", "w"), separators=(",", ":"))
        for s in have:
            a("destroy", session=s)
        a.close()


if __name__ == "__main__":
    main()
