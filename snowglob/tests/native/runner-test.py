#!/usr/bin/env python3
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
RUNNER = HERE / "runner.sh"
# The line the control adds: "walls" judged as a difference of the host. It is not one: packaging/public-ci/setup.sh makes the runner
# Linux as the reference (AppArmor, /dev), and then our machine has to answer as Linux does.
WALLS = 'known="$known|walls, (user|root), [14] CPUs"'
ANCHOR = "known='control, freed frames back to the host at once|control, freed frames used at once'"


def log(extra):
    return "\n".join(["pass  ok"] * 300 + extra + ["SOMETHING FAILED", ""])


KNOWN = log([
    "FAIL  socket options of root: 90112 compared, 48 wrong",
    "NOT RUN  forks: no program or no CI_ROOT",
    "NOT RUN  the model goes the way of our kernel: no TLC, see verify/tools.sh",
])


def run(source, text):
    with tempfile.TemporaryDirectory() as d:
        d = Path(d)
        script = d / "runner.sh"
        record = d / "native.log"
        script.write_text(source)
        record.write_text(text)
        return subprocess.run(["sh", str(script), str(record)], capture_output=True, text=True)


def main(argv):
    source = RUNNER.read_text()
    if not argv:
        checks = [
            ("host kernel differences", run(source, KNOWN), 0),
            ("an unexpected difference", run(source, log(["FAIL  an unexpected difference"])), 1),
            ("random sequences", run(source, log(["FAIL  random sequences: seed 1: 20000 sequences, 20 differ"])), 1),
            ("walls, user", run(source, log(["FAIL  walls, user, 1 CPUs: 350 lines as on Linux"])), 1),
            ("walls, root", run(source, log(["FAIL  walls, root, 4 CPUs: 345 lines as on Linux"])), 1),
            ("a log without an end", run(source, "pass  ok\n"), 1),
        ]
        bad = 0
        for name, r, want in checks:
            ok = r.returncode == want
            bad += not ok
            print(f"{'pass  ' if ok else 'FAIL  '}{name}: exit {r.returncode}, expected {want}")
            if not ok:
                print((r.stdout + r.stderr)[:1000])
        print("ALL AS EXPECTED" if not bad else f"{bad} FAILED")
        return bool(bad)
    if argv != ["--plant"]:
        sys.exit("usage: runner-test.py [--plant]")
    if WALLS in source or ANCHOR not in source:
        print("NOT RUN: runner.sh does not have the line the control goes after, or judges walls as known already")
        return 1
    lines = source.splitlines(keepends=True)
    at = next(i for i, line in enumerate(lines) if line.startswith(ANCHOR)) + 1
    planted = "".join(lines[:at] + [WALLS + "\n"] + lines[at:])
    r = run(planted, log(["FAIL  walls, user, 1 CPUs: 350 lines as on Linux"]))
    ok = r.returncode == 0
    print(f"{'ok   ' if ok else 'WRONG'} with walls judged as known the test above would fail: exit {r.returncode}")
    print("ALL FOUND" if ok else "NOT FOUND")
    return not ok


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
