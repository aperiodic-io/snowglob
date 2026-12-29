#!/usr/bin/env python3
"""cpus.py BACKEND... [--cpus 1,2,4] [--rounds 2] [--cmd C] [--perf DIR]: one command (a Go build with an empty cache) on more and more CPUs, alternating.

Prints seconds, CPU seconds, how much of them the host's kernel took, page faults and context switches of the host, and with --perf records
where the CPU time goes on the whole machine (perf, 999 samples a second, cpu-clock).
"""
import argparse, fcntl, json, os, signal, statistics as st, subprocess, time

import agentbench
import backends as B
import real as X
from tools_sessions import GO

p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
p.add_argument("backend", nargs="+")
p.add_argument("--cpus", default="1,2,4")
p.add_argument("--rounds", type=int, default=2)
p.add_argument("--cmd", default=GO + "rm -rf /root/.cache/go-build /tmp/app; go build -o /tmp/app ./cmd/app; echo $?")
p.add_argument("--perf")
p.add_argument("--out")
o = p.parse_args()
lock = open("/tmp/agentbench.lock", "w")
fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
os.environ["BENCH_ROOT"] = "tools"
B.ROOTS = "tools"
PERF = "/usr/lib/linux-tools/6.8.0-163-generic/perf"


def counters():
    s = dict(l.split() for l in open(f"{B.CPU}/cpuacct.stat"))
    v = dict(l.split() for l in open("/proc/vmstat"))
    ctx = next(int(l.split()[1]) for l in open("/proc/stat") if l.startswith("ctxt"))
    return [B.cpu_ns() / 1e9, int(s["system"]) / 100, int(v["pgfault"]) / 1e3, ctx / 1e3]


rows = {}
for i in range(o.rounds):
    for n in map(int, o.cpus.split(",")):
        for b in o.backend:
            agentbench.reset()
            all_cpus = os.sched_getaffinity(0)
            os.sched_setaffinity(0, range(n))
            os.environ["BK_CPUS"] = str(n)
            a = X.Adapter(b, f"/tmp/cpus-{X.base(b)}.log")
            os.sched_setaffinity(0, all_cpus)
            a("create", session="s")
            if o.perf:
                os.makedirs(o.perf, exist_ok=True)
                rec = subprocess.Popen([PERF, "record", "-q", "-a", "-e", "cpu-clock", "-F", "999", "-g", "-o", f"{o.perf}/{X.base(b)}-{n}.data"], stderr=subprocess.DEVNULL)
                time.sleep(1)
            c, t = counters(), time.perf_counter()
            r = a("exec", session="s", command=o.cmd, timeout_s=300)
            t = time.perf_counter() - t
            c = [y - x for x, y in zip(c, counters())]
            if o.perf:
                rec.send_signal(signal.SIGINT)
                rec.wait()
            assert r["code"] == 0, r
            a("destroy", session="s")
            a.close()
            rows.setdefault((n, X.base(b)), []).append([t, *c])
print("| CPUs | backend | s | CPU s | of it system | page faults, thousands | context switches, thousands |\n|" + "---|" * 7)
for (n, b), v in sorted(rows.items()):
    print(f"| {n} | {b} | " + " | ".join(f"{st.median(x):.1f} ({min(x):.1f} to {max(x):.1f})" for x in zip(*v)) + " |")
if o.out:
    json.dump([[*k, v] for k, v in rows.items()], open(o.out, "w"))
