#!/usr/bin/env python3
"""pair.py OLD NEW ROOT [ROUNDS] [CPU]: both builds do the same work at the same time on one CPU, so that what disturbs one disturbs the other; compared is the CPU time each used, with all its processes.
Finer than speed.py where the machine is noisy. Says the median of new/old over the rounds, its quarters, and how often new was the cheaper one."""
import os, statistics, subprocess, sys
old, new, root = sys.argv[1:4]; rounds = int((sys.argv[4:] or [12])[0]); cpu = (sys.argv[5:] or ["1"])[0]
def both(n, kind, swap):
    p = [(w, subprocess.Popen(["taskset", "-c", cpu, w, "run", root, "1", "--", "/bin/speed", str(n), kind], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=dict(os.environ, PK_SECS="60"))) for w in ((new, old) if swap else (old, new))]; t = []
    for w, q in p: o = q.stdout.read(); _, st, r = os.wait4(q.pid, 0); q.returncode = st; assert b"ok" in o and b"WRONG" not in o, o; t.append(r.ru_utime + r.ru_stime)
    return t[::-1] if swap else t
for kind in "tcp", "udp", "unix", "unixdgram", "seqpacket":
    for what, n in ("round trips", 40000), ("bytes", 10):
        if (kind, what) == ("udp", "bytes"): continue
        r = [both(n, kind, i % 2) for i in range(rounds)]; q = sorted(b / a for a, b in r); f = statistics.quantiles(q, n=4)
        print(f"{kind:10} {what:12} {statistics.median(a for a, b in r):6.2f} s -> {statistics.median(b for a, b in r):6.2f} s  {100 * (f[1] - 1):+5.1f} %  ({100 * (f[0] - 1):+.1f} to {100 * (f[2] - 1):+.1f}; cheaper in {sum(x < 1 for x in q)} of {rounds})", flush=True)
