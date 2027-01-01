#!/usr/bin/env python3
"""turns.py: how long a neighbour waits beside one large session that never stands still, and how far the large one gets, on two builds;
and what two large sessions that never end cost on the disk.

Runs the test `a_large_session_does_not_starve_its_neighbours` of tests/real.rs in two test programs of `--test real` (built with
`--bins --examples` in their trees), in turn, ROUNDS times each, and takes its line `STARVE ... neighbour_ms=N large_passes=P`. The
test prints it only after it has checked the answers: the neighbour's file has all its bytes, and every page of the large one holds
the number of its passes, after it came back from the disk too. A build in which the neighbour waits fails the test's bound after
that line; the line counts all the same. Prints p50 and p99 (of 5 rounds: the largest) of both numbers for each build.

In the same rounds the test `two_large_sessions_that_never_end_do_not_wear_out_the_disk`: two sessions of 512 MiB that rewrite their
memory for 40 s each. Its line `TWO wall_ms=W read_mib=R written_mib=X passes=P`: the wall time from the first command to the last
answer, what the server read from and wrote to the disk (/proc/PID/io), and the passes of both. It comes before the test checks that
every page was right and that both ended at their limit, and counts all the same; a failed test is said.

    turns.py BEFORE_TEST_PROGRAM AFTER_TEST_PROGRAM [ROUNDS]     needs SNOWGLOB_REAL_DATA=DIR
"""
import os
import re
import statistics
import subprocess
import sys

LINE = re.compile(r"STARVE planted=false neighbour_ms=(\d+) large_passes=(\d+)")
TWO = re.compile(r"TWO wall_ms=(\d+) read_mib=(\d+) written_mib=(\d+) passes=(\d+)")


def once(program, test="a_large_session_does_not_starve_its_neighbours", line=LINE):
    r = subprocess.run([program, test, "--exact", "--include-ignored", "--nocapture", "--test-threads=1"], capture_output=True, text=True,
                       timeout=600)
    m = line.search(r.stdout + r.stderr)
    if not m:
        sys.exit(f"{program}: no line {line.pattern.split()[0]}, exit {r.returncode}:\n{(r.stdout + r.stderr)[-3000:]}")
    if r.returncode != 0:
        print(f"{program} {test}: the test failed (exit {r.returncode}); its line counts all the same", flush=True)
    return tuple(int(g) for g in m.groups())


def pct(v, p):
    v = sorted(v)
    return v[min(len(v) - 1, round(p / 100 * (len(v) - 1)))]


def main():
    if len(sys.argv) < 3 or "SNOWGLOB_REAL_DATA" not in os.environ:
        sys.exit(__doc__)
    progs, rounds = sys.argv[1:3], int(sys.argv[3]) if len(sys.argv) > 3 else 5
    got, two = {p: [] for p in progs}, {p: [] for p in progs}
    for n in range(rounds):
        for p in progs:
            got[p].append(once(p))
            two[p].append(once(p, "two_large_sessions_that_never_end_do_not_wear_out_the_disk", TWO))
            side = "before" if p == progs[0] else "after"
            print(f"round {n + 1} {side}: neighbour {got[p][-1][0]} ms, large {got[p][-1][1]} passes; two large: {two[p][-1]}", flush=True)
    for name, p in zip(("before", "after"), progs):
        ms, passes = [g[0] for g in got[p]], [g[1] for g in got[p]]
        print(f"{name}: neighbour ms p50 {statistics.median(ms):.0f} p99 {pct(ms, 99)}; large passes p50 {statistics.median(passes):.0f} "
              f"p99-low {pct(passes, 1)} (all: {ms}, {passes})")
        for k, what in enumerate(("wall ms", "read MiB", "written MiB", "passes")):
            v = [t[k] for t in two[p]]
            print(f"{name}: two large, {what} p50 {statistics.median(v):.0f} p99 {pct(v, 99)} (all: {v})")


if __name__ == "__main__":
    main()
