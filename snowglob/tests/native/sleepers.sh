#!/bin/sh
# sleepers.sh PK [ROUNDS]: how late sleeping programs wake without (PK_EARLY=0) and with a process made ready before the timer, and natively, alternating.
# The tests are in test.sh (naps). PK is built with --features hostile; needs the containers xcc and xpy, see guest/setup.sh.
cd "$(dirname "$0")"; PK=$(realpath "$1"); N=${2:-5}; c() { echo /proc/$(docker inspect -f '{{.State.Pid}}' $1)/root; }; R=$(c xcc); Y=$(c xpy); T=$(mktemp); trap 'rm -f $T' EXIT
gcc -O2 -static -w guest/sleeper.c -o /tmp/sleeper && docker cp -q /tmp/sleeper xcc:/usr/local/bin/sleeper
# PK_HOLD=1: the machine has given everything back before each sleep ends. Otherwise it stops doing so when it is woken again and again.
for r in $(seq $N); do for a in "10 60" "100 12" "1000 3"; do for n in 1 4; do for w in "PK_EARLY=0" "PK_EARLY=1400" "PK_EARLY=0 PK_HOLD=1" "PK_EARLY=1400 PK_HOLD=1"; do
    echo "$n|$a|$w|$(env $w timeout 25 $PK run $R $n -- sleeper $a 2>&1 | grep -a sleeper:)" >> $T; done; done; echo "0|$a|native|$(/tmp/sleeper $a)" >> $T; done; done
python3 - $T <<'P'
import re, sys
d = {}
for l in open(sys.argv[1]):
    n, a, w, t = l.split('|'); m = re.search(r'by ([\d.]+) ms.*, ([\d.]+) at most', t)
    d.setdefault((int(a.split()[0]), int(n), w), []).append((float(m[1]), float(m[2])) if m else (999, 999))
for (a, n, w), v in d.items():
    m = sorted(x[0] for x in v); print(f"{a:5} ms, {n} CPUs, {w:24} late by {m[len(m)//2]:.3f} ms (median of rounds; {m[0]:.3f} to {m[-1]:.3f}), worst {max(x[1] for x in v):.3f}")
P
# The price: 100 machines, each a Python that wakes every second.
C="import time
late=n=0
e=time.monotonic()+12
while time.monotonic()<e:
    t=time.monotonic(); time.sleep(1); late+=time.monotonic()-t-1; n+=1
print(n,int(late/n*1e6))"
av() { awk '/MemAvailable/{print $2}' /proc/meminfo; }
for r in $(seq $N); do for e in 0 1400; do sleep 1; a=$(av); PK_EARLY=$e PK_SECS=60 timeout 60 $PK many $Y 1 100 -- /usr/bin/env python3 -c "$C" > $T 2>&1 & p=$!; sleep 11; b=$(av); wait $p; echo "early $e: $(( (a-b)/100 )) KB per machine; $(grep -a machines $T)"; done; done
