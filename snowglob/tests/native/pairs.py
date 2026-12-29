#!/usr/bin/env python3
"""pairs.py OLD NEW ROOT [ROUNDS (9)]: two builds of `pk` in turns, on what a filter or a change in the stub could slow down.

Without Docker, unlike scripts/perf-gate.py, whose case `short` is the same as the first line. ROOT is an unpacked Alpine.
Each answer is checked. Prints p50 and p99 of each side, and the mean ratio new/old with its 95% interval."""
import math, os, statistics as st, subprocess, sys, time
OLD, NEW, ROOT = sys.argv[1:4]
N = int((sys.argv + ["9"])[4])
CASES = {
    # Each program is a process of the host's, taken from the ones that wait, or started.
    "1,000 short programs, ms": ("i=0; while [ $i -lt 1000 ]; do /bin/true || exit 1; i=$((i+1)); done; echo made $i", "made 1000", 1e3),
    # Every byte is a read and a write that stop the guest.
    "a call of the guest, us": ("dd if=/dev/zero of=/dev/null bs=1 count=300000 2>&1", "300000+0 records out", 1e6 / 600000),
    # Copies between the guest's memory and ours: 2 GB through a pipe, in pieces of 64 kB.
    "2 GB through a pipe, ms": ("dd if=/dev/zero bs=64k count=32768 2>/dev/null | wc -c", "2147483648", 1e3),
    # Small structures and paths: stat of a file, 200,000 times.
    "a stat, us": ("i=0; while [ $i -lt 200000 ]; do [ -f /etc/passwd ] || exit 1; i=$((i+1)); done; echo made $i", "made 200000", 1e6 / 200000),
}
T95 = {31: 2.042, 5: 2.776, 7: 2.447, 9: 2.306, 11: 2.228, 15: 2.145, 21: 2.086}
env = {"PATH": os.environ["PATH"], "HOME": "/"}
load = os.getloadavg()[0]
for name, (what, answer, unit) in CASES.items():
    got = {OLD: [], NEW: []}
    for r in range(N + 1):
        for b in (OLD, NEW) if r % 2 else (NEW, OLD):
            t = time.monotonic()
            p = subprocess.run([b, "run", ROOT, "4", "--", "sh", "-c", what], env=env, capture_output=True, text=True, timeout=120)
            t = time.monotonic() - t
            if p.returncode or answer not in p.stdout:
                sys.exit(f"WRONG {b}: {p.returncode} {p.stdout[-300:]} {p.stderr[-300:]}")
            if r:  # the first round only warms up
                got[b].append(t * unit)
    d = [math.log(n / o) for o, n in zip(got[OLD], got[NEW])]
    half = T95.get(N, 2.8) * st.stdev(d) / math.sqrt(N)
    side = lambda x: f"{st.median(x):.4g} (p99 {max(x):.4g})"
    print(f"{name}: old {side(got[OLD])}, new {side(got[NEW])}, new/old {math.exp(st.mean(d)):.3f} [{math.exp(st.mean(d) - half):.3f}, {math.exp(st.mean(d) + half):.3f}]")
print(f"{N} rounds in turns, {os.cpu_count()} CPUs, load {load:.1f} at the start")
