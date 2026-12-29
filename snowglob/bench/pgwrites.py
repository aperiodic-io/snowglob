#!/usr/bin/env python3
"""pgwrites.py ROOT ROUNDS PK...: PostgreSQL's reads and writes per second with several builds of pk by turns, natively on 4 CPUs. ROOT is the files of
the container xpg (tests/native/guest/setup.sh). The first is the measure; give copies of it, and of the others, under other names as well: how
far those lie apart is the noise. The last line has the raw values of each round."""
import os, random, re, statistics as st, subprocess, sys
root, n, pks = sys.argv[1], int(sys.argv[2]), sys.argv[3:]
print("load", open("/proc/loadavg").read().split()[:3], next(l for l in open("/proc/cpuinfo") if "model name" in l).split(":")[1].strip(), flush=True)
got = {p: [] for p in pks}
for i in range(n):
    for p in pks[i % len(pks):] + pks[:i % len(pks)]:
        r = subprocess.run([p, "run", root, "4", "--", "/bench.sh", "4", "3"], env={**os.environ, "PK_UID": "70", "PK_SECS": "110"},
                           stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        m = re.search(r"(?m)^(\d+) (\d+)$", r.stdout)
        if r.returncode or not m or "exit 0" not in r.stdout: sys.exit(f"WRONG {p} {r.returncode} {r.stdout[-500:]}")
        got[p].append((int(m[1]), int(m[2])))
random.seed(1)
for k, what in enumerate(("reads/s", "writes/s")):
    for p in pks:
        q = [b[k] / a[k] for a, b in zip(got[pks[0]], got[p])]
        b = sorted(st.median(random.choices(q, k=n)) for _ in range(4000))
        print(f"{what:9} {os.path.basename(p):14} median {st.median(x[k] for x in got[p]):8.0f}  to the first {st.median(q):.3f} [{b[100]:.3f}, {b[3900]:.3f}] n={n}")
print('raw', {os.path.basename(p): x for p, x in got.items()})
