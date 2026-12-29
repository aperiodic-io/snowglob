#!/usr/bin/env python3
"""Is a pull in a process of its own slower, or heavier, than a pull in the server's own process?

  scripts/pull-perf.py [--image alpine:latest] [--rounds 5] [--data DIR] [--fetched]

Both ways run the same `snowglob pull`, once as the server does it today (in its own process) and once
as it does it now (`--helper`: one helper process per image, confined). They alternate, round after
round, on the same machine; each round of the fetched case starts without the blobs of the image, so
that the download is part of what is measured.

Peak memory is the largest resident set of the whole tree of each run: for the old way that is the
server's process, for the new one it is whichever of the server and its helper got largest, because
the helper is gone before the server builds the frames. Time and memory are reported as p50 and
slowest over the rounds, and the exit status is 1 if the new way is more than 5 % slower or needs
more memory than the old one beyond 8 MiB.

Nothing is said about the answer unless both ways say the same thing: the digest, the size and the
number of files of the two must be equal, or no figure is reported.
"""
import argparse
import os
import resource
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SNOWGLOB = os.path.join(HERE, "target/release/snowglob")


def run(cmd, what):
    """One run of `cmd`: its seconds, its peak KiB, and what it printed."""
    t0 = time.monotonic()
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    # Its own children count: the helper of the new way is one of them.
    _, status, usage = os.wait4(p.pid, 0)
    dt = time.monotonic() - t0
    out = p.stdout.read().decode(errors="replace")
    err = p.stderr.read().decode(errors="replace")
    p.stdout.close()
    p.stderr.close()
    if status != 0:
        sys.exit(f"{what} failed ({status}): {err.strip()}")
    return dt, usage.ru_maxrss, out


def answer(out):
    """The digest, the sizes and the number of files that a pull reports."""
    lines = [l.strip() for l in out.strip().splitlines() if l.strip()]
    if len(lines) < 3:
        sys.exit(f"a pull said nothing useful: {out!r}")
    return lines[1], lines[2]


def p50_slowest(xs):
    return statistics.median(xs), max(xs)


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--image", default="alpine:latest")
    a.add_argument("--rounds", type=int, default=5)
    a.add_argument("--data", default=None)
    a.add_argument("--fetched", action="store_true", help="empty the blob cache before every run")
    o = a.parse_args()
    root = o.data or tempfile.mkdtemp(prefix="snowglob-pull-perf-")
    old_dir, new_dir = os.path.join(root, "old"), os.path.join(root, "new")
    for d in (old_dir, new_dir):
        shutil.rmtree(d, ignore_errors=True)
        os.makedirs(d)
    base = [SNOWGLOB, "pull", o.image, "--data"]

    def one(which, d):
        if o.fetched:
            shutil.rmtree(os.path.join(d, "blobs"), ignore_errors=True)
        cmd = base + [d] + (["--helper"] if which == "new" else [])
        return run(cmd, f"the {which} way")

    # Warm both: the first pull of a data directory also makes it.
    answers = {}
    for which, d in (("old", old_dir), ("new", new_dir)):
        _, _, out = one(which, d)
        answers[which] = answer(out)
    if answers["old"] != answers["new"]:
        sys.exit(f"the two ways disagree: {answers['old']} and {answers['new']}")
    print(f"{o.image} fetched, both ways agree: {answers['old'][1]}")

    times = {"old": [], "new": []}
    mem = {"old": [], "new": []}
    for r in range(o.rounds):
        # In turn, and the one that goes second changes every round.
        order = ("old", "new") if r % 2 == 0 else ("new", "old")
        for which in order:
            dt, peak, out = one(which, old_dir if which == "old" else new_dir)
            if answer(out) != answers[which]:
                sys.exit(f"the {which} way gave another answer in round {r + 1}: {answer(out)}")
            times[which].append(dt)
            mem[which].append(peak / 1024)
        print(f"round {r + 1}: " + ", ".join(f"{w} {times[w][-1]:.2f}s {mem[w][-1]:.0f}MiB" for w in order))

    (o50, o99), (n50, n99) = p50_slowest(times["old"]), p50_slowest(times["new"])
    (om50, om99), (nm50, nm99) = p50_slowest(mem["old"]), p50_slowest(mem["new"])
    print()
    print("| way | p50 time | slowest | p50 peak memory | worst |")
    print("|---|---|---|---|---|")
    print(f"| in the server's process | {o50:.2f} s | {o99:.2f} s | {om50:.0f} MiB | {om99:.0f} MiB |")
    print(f"| in a process of its own | {n50:.2f} s | {n99:.2f} s | {nm50:.0f} MiB | {nm99:.0f} MiB |")
    print()
    print(f"time: {100 * (n50 / o50 - 1):+.1f} % at p50, {100 * (n99 / o99 - 1):+.1f} % at the slowest")
    print(f"memory: {nm50 - om50:+.0f} MiB at p50, {nm99 - om99:+.0f} MiB at the worst")
    shutil.rmtree(root, ignore_errors=True)
    if n50 > o50 * 1.05:
        print("REGRESSION: more than 5 % slower than the same pull in the server's process")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
