#!/usr/bin/env python3
"""sign_ins.py: how long a key holder waits, and how often one is refused, beside 400 clients that sign in with a key nobody has, on
two builds.

Runs the test `wrong_sign_ins_hold_up_nobody` of tests/server_access.rs in two test programs of `--test server_access` (built with
`--bins --examples` in their trees: the test starts that tree's examples/fakeserve), in turn, ROUNDS times each, and takes its line
`SIGN_INS requests=N refused=R p50_ms=A p99_ms=B most_ms=C`. The test prints it after each key holder's request has been answered:
a request counts as refused unless it got 200 with the list of sessions. A run in which some were refused fails the test after that
line; the line counts all the same, and the failure is said. With BUSY, as many processes that only spin run beside, as on a loaded
host. Prints, for each build, p50 and p99 over the rounds of each number (of 5 rounds p99 is the largest), and all refusals.

    sign_ins.py BEFORE_TEST_PROGRAM AFTER_TEST_PROGRAM [ROUNDS] [BUSY]
"""
import re
import subprocess
import sys

LINE = re.compile(r"SIGN_INS requests=(\d+) refused=(\d+) p50_ms=([\d.]+) p99_ms=([\d.]+) most_ms=([\d.]+)")


def once(program):
    r = subprocess.run([program, "wrong_sign_ins_hold_up_nobody", "--exact", "--nocapture", "--test-threads=1"], capture_output=True,
                       text=True, timeout=300)
    m = LINE.search(r.stdout + r.stderr)
    if not m:
        sys.exit(f"{program}: no line SIGN_INS, exit {r.returncode}:\n{(r.stdout + r.stderr)[-3000:]}")
    if r.returncode != 0:
        print(f"{program}: the test failed (exit {r.returncode}); its line counts all the same", flush=True)
    return int(m[1]), int(m[2]), float(m[3]), float(m[4]), float(m[5])


def pct(v, p):
    v = sorted(v)
    return v[min(len(v) - 1, round(p / 100 * (len(v) - 1)))]


def main():
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    progs = sys.argv[1:3]
    rounds = int(sys.argv[3]) if len(sys.argv) > 3 else 5
    busy = int(sys.argv[4]) if len(sys.argv) > 4 else 0
    spin = [subprocess.Popen([sys.executable, "-I", "-c", "while True: pass"]) for _ in range(busy)]
    got = {p: [] for p in progs}
    try:
        for n in range(rounds):
            for p in progs:
                got[p].append(once(p))
                print(f"round {n + 1} {p}: {got[p][-1]}", flush=True)
    finally:
        for s in spin:
            s.kill()
    print(f"{rounds} rounds each, in turn, beside {busy} spinning processes")
    for name, p in zip(["before", "after"], progs):
        v = got[p]
        refused, asked = sum(x[1] for x in v), sum(x[0] for x in v)
        cols = ", ".join(f"{k} p50 {pct([x[i] for x in v], 50):.1f} p99 {pct([x[i] for x in v], 99):.1f} ms"
                         for i, k in [(2, "median wait"), (3, "p99 wait"), (4, "longest wait")])
        print(f"{name}: {refused} of {asked} refused; {cols}")


if __name__ == "__main__":
    main()
