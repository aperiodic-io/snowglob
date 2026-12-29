#!/usr/bin/env python3
"""speed.py OLD NEW ROOT [ROUNDS] [CPUS] [KIND]: speed.c with two builds of pk, taking turns; medians over the rounds of p50, p99 and MB/s, and the difference. ROOT needs /bin/speed."""
import os, statistics, subprocess, sys
old, new, root = sys.argv[1:4]; rounds = int((sys.argv[4:] or [7])[0]); cpus = (sys.argv[5:] or ["2"])[0]; got = {}
for i in range(rounds):
    for w in ((old, new) if i % 2 == 0 else (new, old)):
        o = subprocess.run([w, "run", root, cpus, "--", "/bin/speed"] + (["20000", sys.argv[6]] if sys.argv[6:] else []), capture_output=True, text=True, env=dict(os.environ, PK_SECS="60")).stdout.splitlines()
        assert "ok" in o, o[-3:]
        for l in o[:o.index("ok")]:
            k, what, a, b = l.split(); got.setdefault((k, what), {}).setdefault(w, []).append((int(a), int(b)))
print(f"{rounds} rounds, {cpus} CPUs; median of the rounds, old -> new"); med = statistics.median
for (k, what), d in got.items():
    r = lambda j: (med(x[j] for x in d[old]), med(x[j] for x in d[new])); a, b = r(0); s = f"{k:10} {what:5} {a:8.0f} -> {b:8.0f} {100 * (b / a - 1):+6.1f} %"
    lo = lambda w: f"{min(x[0] for x in d[w])}..{max(x[0] for x in d[w])}"
    if what == "rtt": c, e = r(1); s += f"   p99 {c:8.0f} -> {e:8.0f} {100 * (e / c - 1):+6.1f} %"
    q = statistics.quantiles; a, b = (q((x[0] for x in d[w]), n=4)[what != "rtt" and 2 or 0] for w in (old, new)); s += f"   better quarter {100 * (b / a - 1):+.1f} %"
    print(s + f"   ({lo(old)} / {lo(new)})")
