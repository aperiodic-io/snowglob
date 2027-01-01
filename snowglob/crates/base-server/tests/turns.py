#!/usr/bin/env python3
"""turns.py: how long a neighbour waits beside one large session that never stands still, and how far the large one gets, on two builds.

Runs the test `a_large_session_does_not_starve_its_neighbours` of tests/real.rs in two test programs of `--test real` (built with
`--bins --examples` in their trees), in turn, ROUNDS times each, and takes its line `STARVE ... neighbour_ms=N large_passes=P`. The
test prints it only after it has checked the answers: the neighbour's file has all its bytes, and every page of the large one holds
the number of its passes, after it came back from the disk too. A build in which the neighbour waits fails the test's bound after
that line; the line counts all the same. Prints p50 and p99 (of 5 rounds: the largest) of both numbers for each build.

    turns.py BEFORE_TEST_PROGRAM AFTER_TEST_PROGRAM [ROUNDS]     needs SNOWGLOB_REAL_DATA=DIR
"""
import os
import re
import statistics
import subprocess
import sys

LINE = re.compile(r"STARVE planted=false neighbour_ms=(\d+) large_passes=(\d+)")


def once(program):
    r = subprocess.run([program, "a_large_session_does_not_starve_its_neighbours", "--exact", "--include-ignored", "--nocapture",
                        "--test-threads=1"], capture_output=True, text=True, timeout=600)
    m = LINE.search(r.stdout + r.stderr)
    if not m:
        sys.exit(f"{program}: no line STARVE, exit {r.returncode}:\n{(r.stdout + r.stderr)[-3000:]}")
    return int(m.group(1)), int(m.group(2))


def pct(v, p):
    v = sorted(v)
    return v[min(len(v) - 1, round(p / 100 * (len(v) - 1)))]


def main():
    if len(sys.argv) < 3 or "SNOWGLOB_REAL_DATA" not in os.environ:
        sys.exit(__doc__)
    progs, rounds = sys.argv[1:3], int(sys.argv[3]) if len(sys.argv) > 3 else 5
    got = {p: [] for p in progs}
    for n in range(rounds):
        for p in progs:
            got[p].append(once(p))
            print(f"round {n + 1} {'before' if p == progs[0] else 'after'}: neighbour {got[p][-1][0]} ms, large {got[p][-1][1]} passes",
                  flush=True)
    for name, p in zip(("before", "after"), progs):
        ms, passes = [g[0] for g in got[p]], [g[1] for g in got[p]]
        print(f"{name}: neighbour ms p50 {statistics.median(ms):.0f} p99 {pct(ms, 99)}; large passes p50 {statistics.median(passes):.0f} "
              f"p99-low {pct(passes, 1)} (all: {ms}, {passes})")


if __name__ == "__main__":
    main()
