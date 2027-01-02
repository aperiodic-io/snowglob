#!/usr/bin/env python3
"""What an edge-triggered set watching a set costs: nested-epoll-cost.py NAME=PK NAME=PK [--rounds N] [--calls N]

PK: a `pk` built with `cargo build --release -p pk`. One process holds an inner epoll set of ITEMS descriptors of one pipe that
has a byte in it, all ready, and an outer set that watches the inner one; it calls `epoll_wait` on the outer set CALLS times. The
inner set is looked into at each call. Cases: `lt-1` and `lt-400`, the outer set level-triggered, with 1 and 400 items in the
inner set; `et-400`, edge-triggered with 400 items, where the inner set is told once and every later call finds nothing new.
Each round runs every case with every PK, the order changing with each round. The answer is checked: the count of events the
program prints. Prints p50 and p99 of the time of a run in ms for each case and PK, over all rounds. Run it on a quiet machine;
say what else ran."""
import argparse, os, re, shutil, statistics, subprocess, sys, tempfile

PROG = r"""
#include <stdio.h>
#include <stdlib.h>
#include <sys/epoll.h>
#include <unistd.h>
int main(int argc, char **argv) {
    int calls = atoi(argv[1]), items = atoi(argv[2]), et = atoi(argv[3]), p[2];
    if (pipe(p) || write(p[1], "x", 1) != 1) return 1;
    int inner = epoll_create1(0), outer = epoll_create1(0);
    struct epoll_event ev = {.events = EPOLLIN}, out[1];
    for (int i = 0; i < items; i++)
        if (epoll_ctl(inner, EPOLL_CTL_ADD, i ? dup(p[0]) : p[0], &ev)) return 2;
    ev.events = EPOLLIN | (et ? EPOLLET : 0);
    if (epoll_ctl(outer, EPOLL_CTL_ADD, inner, &ev)) return 3;
    long n = 0;
    for (int i = 0; i < calls; i++)
        n += epoll_wait(outer, out, 1, 0);
    printf("events %ld\n", n);
    return 0;
}
"""
CASES = {"lt-1": (1, 0), "lt-400": (400, 0), "et-400": (400, 1)}

a = argparse.ArgumentParser()
a.add_argument("pk", nargs="+", help="NAME=PATH")
a.add_argument("--rounds", type=int, default=5)
a.add_argument("--calls", type=int, default=20000)
a = a.parse_args()
pks = [p.split("=", 1) for p in a.pk]
root = tempfile.mkdtemp(prefix="nested-epoll-cost-")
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
        items, et = CASES[case]
        env = {"PATH": os.environ["PATH"], "PK_SECS": "300"}
        out = subprocess.run([pk, "run", root, "1", "--", "/t", str(a.calls), str(items), str(et)], capture_output=True, text=True, env=env)
        want = 1 if et else a.calls
        if out.stdout.strip() != f"events {want}":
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
    print(f"{case:8} {name:8} p50 {statistics.median(v):9.1f} ms  p99 {p99:9.1f} ms  runs {len(v)}: {' '.join(f'{x:.0f}' for x in v)}")
