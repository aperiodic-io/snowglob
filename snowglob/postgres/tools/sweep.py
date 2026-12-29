#!/usr/bin/env python3
"""sweep.py --root R --data D < variants: run wake.py for many configurations, three at a time.

One variant per line: `name | arg arg ...` (arguments of wake.py). Prints one row per variant."""
import concurrent.futures, itertools, json, os, subprocess, sys, tempfile
here = os.path.dirname(os.path.abspath(__file__))
common, names = sys.argv[1:], ["connect+auth(trust)+SELECT 1", "connect+auth(scram)+SELECT 1", "SELECT 1, warm backend", "UPDATE one row + commit, warm"]
jobs = [l.split("|", 1) for l in sys.stdin.read().splitlines() if l.strip() and not l.startswith("#")]
free = __import__("queue").Queue()
for cpu in (1, 2, 3): free.put(cpu)
sys.path.insert(0, here)
import wake

def run(job):
    cpu = free.get()
    try:
        with tempfile.NamedTemporaryFile() as f:
            r = subprocess.run([sys.executable, here + "/wake.py", *common, "--port", str(5480 + cpu), "--cpu", str(cpu), "--json", f.name, *job[1].split()], capture_output=True, text=True)
            if r.returncode: return job[0], (r.stderr or r.stdout)[-300:]
            return job[0], json.load(open(f.name))
    finally: free.put(cpu)

print("| variant | " + " | ".join(f"{n}: k insns / syscalls / switches / dirtied / touched / bound us" for n in names) + " |\n|---|" + "---|" * len(names))
with concurrent.futures.ThreadPoolExecutor(3) as ex:
    for name, res in ex.map(run, jobs):
        if isinstance(res, str): print(f"| {name.strip()} | FAILED: {res} |"); continue
        cells = []
        for n in names:
            a = next(p["answer"] for p in res if p["name"] == n)
            cells.append(f"{a['insns']/1e3:.0f} / {a['syscalls']} / {a['switches']} / {a['dirty']} / {a['touched']} / **{wake.bound(a, 0.35)[0]:.0f}**")
        print(f"| {name.strip()} | " + " | ".join(cells) + " |", flush=True)
