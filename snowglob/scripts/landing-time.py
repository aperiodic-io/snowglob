#!/usr/bin/env python3
"""How long a landing takes for a change of one crate: with the tests of all crates, and with those that affected.py picks, in turns.
With several crates each has a turn in each round, and the run of all, which is the same for each, changes the first.

  landing-time.py CRATE... [--rounds 5] [--without STEP=WHY ...] [--skip FILE] [--proofs]

Runs the commands that queue.py would run for the change, in this tree, which must be clean, in the crate at least. Each run adds another
function to the crate, so that each compiles anew, and takes it out at the end. A run that fails is shown and
not counted. The hostile programs aren't in it: they
were picked by part before. A first run of all, not counted, builds everything.
--proofs measures the proofs of Verus and TLC instead: anew each time, and as an earlier run left them.
"""
import argparse
import os
import runpy
import subprocess
import sys
import time
from pathlib import Path

SNOWGLOB = Path(__file__).resolve().parent.parent


def run(what, cmd, env=None):
    t = time.time()
    r = subprocess.run(cmd, cwd=SNOWGLOB, env=os.environ | (env or {}), capture_output=True, text=True)
    t = time.time() - t
    steps = " ".join(f"{w[0]} {w[2]}" for w in map(str.split, r.stdout.splitlines()) if len(w) == 3 and w[1] == "ok" and w[2][:-1].isdigit() and w[2] != "0s")
    print(f"{what:6} {t:6.0f} s  load {os.getloadavg()[0]:.1f}  {steps}", flush=True)
    if r.returncode:
        print(f"FAILED, not counted: {' '.join(cmd)}\n{(r.stdout + r.stderr)[-2500:]}", flush=True)
    return t if not r.returncode else None


def summary(times):
    for what, t in times.items():
        t, n = sorted(x for x in t if x is not None), len(t)
        print(f"{what}: every run failed" if not t else f"{what:6} p50 {t[len(t) // 2]:.0f} s, from {t[0]:.0f} to {t[-1]:.0f} s, {len(t)} of {n} rounds")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("crate", nargs="*")
    p.add_argument("--rounds", type=int, default=5)
    p.add_argument("--without", action="append", default=[])
    p.add_argument("--skip", help="as for check.sh, on both sides")
    p.add_argument("--proofs", action="store_true")
    o = p.parse_args()
    if o.proofs:
        times = {"anew": [], "kept": []}
        for _ in range(o.rounds):
            for what in times:
                times[what].append(run(what, ["scripts/check.sh", "full", "--only", "heart,heart-planted,model"], {"SNOWGLOB_PROOFS_ANEW": "1"} if what == "anew" else {}))
        return summary(times)
    queue = runpy.run_path(str(SNOWGLOB / "scripts/queue.py"), run_name="queue")
    o.without = dict(w.split("=", 1) for w in ["hostile=not measured", *o.without])
    turns = {}
    for c in o.crate:
        file = next(f for f in (SNOWGLOB / "crates" / c / "src" / n for n in ("lib.rs", "main.rs")) if f.exists())
        if subprocess.run(["git", "diff", "--quiet", "HEAD", "--", str(file)], cwd=SNOWGLOB).returncode:
            sys.exit(f"{file} has changes")
        (_, cmd), = queue["steps"]("medium", [f"snowglob/{file.relative_to(SNOWGLOB)}"], str(SNOWGLOB), o, "HEAD")
        if "--crates" not in cmd:
            sys.exit(f"a change of {c} runs everything: nothing to compare")
        cmd = [*cmd[:2], *(["--skip", o.skip] if o.skip else []), *cmd[2:]]
        turns.setdefault("all", (file, cmd[:cmd.index("--crates")]))
        turns[c] = (file, cmd)
        print(f"{c}: {' '.join(cmd)}", flush=True)
    times = {what: [] for what in turns}
    old = {file: file.read_text() for file, _ in turns.values()}

    def turn(i, what):
        file, cmd = turns[what]
        file.write_text(f"{old[file]}\n#[allow(dead_code)]\nfn landing_time_{i}_{what}() -> u32 {{\n    {i}\n}}\n")
        try:
            return run(what if i else "first", cmd)
        finally:
            file.write_text(old[file])

    if turn(0, "all") is None:
        sys.exit("the first run failed")
    for i in range(1, o.rounds + 1):
        for what in turns:
            times[what].append(turn(i, what))
    summary(times)


if __name__ == "__main__":
    sys.exit(main())
