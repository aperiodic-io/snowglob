#!/usr/bin/env python3
"""What readiness costs in the kernel: wake-cost.py NAME=PK NAME=PK [--rounds N] [--trips N]

PK: a `pk` built with `cargo build --release -p pk`. Two processes pass a byte back and forth over two pipes, TRIPS times, in a
machine with 2 CPUs: each trip is two writes that make a pipe readable and two reads that make it writable, so each passes
`Machine::wake`. Three cases: `plain`, nothing with O_ASYNC; `async-other`, a third pipe has signal-driven I/O on, so each wake
looks at the list of such files (`fasync`), which matches nothing; `async-own`, the reading end of one of the two pipes has it on
and SIGIO is ignored, so each trip sends a signal. Each round runs every case with every PK, the order changing with each round.
The answer is checked: the count of trips the program prints. Prints p50 and p99 of the time of a run in ms for each case and PK,
over all rounds. Run it on a quiet machine; say what else ran."""
import argparse, os, re, shutil, statistics, subprocess, sys, tempfile

PROG = r"""
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/wait.h>
#include <unistd.h>
int main(int argc, char **argv) {
    int trips = atoi(argv[1]), mode = atoi(argv[2]), a[2], b[2], o[2];
    char c = 0;
    pipe(a), pipe(b), pipe(o);
    signal(SIGIO, SIG_IGN);
    int other = mode == 1 ? o[0] : mode == 2 ? b[0] : -1;
    if (other >= 0) {
        fcntl(other, F_SETOWN, getpid());
        fcntl(other, F_SETFL, O_ASYNC);
    }
    if (fork() == 0) {
        for (int i = 0; i < trips; i++)
            if (read(a[0], &c, 1) != 1 || write(b[1], &c, 1) != 1)
                _exit(1);
        _exit(0);
    }
    int n = 0, st;
    for (int i = 0; i < trips; i++)
        n += write(a[1], &c, 1) == 1 && read(b[0], &c, 1) == 1;
    wait(&st);
    printf("trips %d %d\n", n, st);
    return 0;
}
"""
CASES = {"plain": 0, "async-other": 1, "async-own": 2}

a = argparse.ArgumentParser()
a.add_argument("pk", nargs="+", help="NAME=PATH")
a.add_argument("--rounds", type=int, default=5)
a.add_argument("--trips", type=int, default=100000)
a = a.parse_args()
pks = [p.split("=", 1) for p in a.pk]
root = tempfile.mkdtemp(prefix="wake-cost-")
src = os.path.join(root, "p.c")
open(src, "w").write(PROG)
subprocess.run(["gcc", "-static", "-O2", "-w", "-o", os.path.join(root, "t"), src], check=True)
os.unlink(src)
times = {}
for r in range(a.rounds):
    order = [(c, p) for c in CASES for p in pks]
    order = order[r % len(order):] + order[: r % len(order)]
    if r % 2:
        order.reverse()
    for case, (name, pk) in order:
        env = {"PATH": os.environ["PATH"], "PK_SECS": "300"}
        out = subprocess.run([pk, "run", root, "2", "--", "/t", str(a.trips), str(CASES[case])], capture_output=True, text=True, env=env)
        if out.stdout.strip() != f"trips {a.trips} 0":
            shutil.rmtree(root)
            sys.exit(f"{name} {case}: wrong answer {out.stdout!r} {out.stderr[-500:]}")
        ms = re.search(r"exit 0, ([0-9.]+) ms", out.stderr)
        if not ms:
            shutil.rmtree(root)
            sys.exit(f"{name} {case}: no time in {out.stderr[-500:]}")
        times.setdefault((case, name), []).append(float(ms[1]))
shutil.rmtree(root)
for (case, name), v in sorted(times.items()):
    v.sort()
    p99 = v[min(len(v) - 1, round(0.99 * (len(v) - 1)))]
    print(f"{case:12} {name:8} p50 {statistics.median(v):9.1f} ms  p99 {p99:9.1f} ms  runs {len(v)}: {' '.join(f'{x:.0f}' for x in v)}")
