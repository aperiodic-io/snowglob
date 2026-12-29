#!/usr/bin/env python3
"""split.py BACKEND... --out DIR: every session of `real` once, each with its own profile of the whole machine (perf, 199 samples a second). stacks.py reads them."""
import argparse, fcntl, json, os, signal, subprocess, time

import agentbench
import real as X
import real_sessions as R

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("backend", nargs="+")
p.add_argument("--out", required=True)
p.add_argument("-s", default=",".join(R.FULL))
o = p.parse_args()
lock = open("/tmp/agentbench.lock", "w")
fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
os.makedirs(o.out, exist_ok=True)
exp = {"answers": json.load(open(X.expect_file()))["full"]}
for b in o.backend:
    agentbench.reset()
    a = X.Adapter(b, f"{o.out}/{X.base(b)}.log")
    for k in o.s.split(","):
        rec = subprocess.Popen(["/usr/lib/linux-tools/6.8.0-163-generic/perf", "record", "-q", "-a", "-e", "cpu-clock", "-F", "199", "-g", "-o", f"{o.out}/{X.base(b)}-{k}.data"], stderr=subprocess.DEVNULL)
        time.sleep(1)
        r = X.one(a, k, R.FULL[k], exp, "p")
        rec.send_signal(signal.SIGINT)
        rec.wait()
        print(X.base(b), k, round(r["tool_ms"] / 1e3, 1), "s, CPU", round(r["cpu_s"], 1), "s", len(r["wrong"]), "wrong", flush=True)
    a.close()
