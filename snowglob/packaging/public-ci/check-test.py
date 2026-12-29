#!/usr/bin/env python3
"""Tests of check.py, the static checks of the public workflows. Each fault must be caught, and each
check has a control: with it taken out of a copy of check.py, the same fault must get through.

  check-test.py

Run from anywhere; reads the files beside it. Nothing is installed and nothing is run of the workflows.
"""
import subprocess
import hashlib
import re
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
CHECK = HERE / "check.py"
# The private runner's name stands in no file; check.py knows it by its SHA-256. The test gives check.py the hash of a decoy name
# in its place and plants the decoy: the same code finds it.
PRIVATE = "decoy-runner-7"
REAL = re.search(r'PRIVATE_RUNNER_SHA256 = "([0-9a-f]{64})"', CHECK.read_text())[1]
SOURCE = CHECK.read_text().replace(REAL, hashlib.sha256(PRIVATE.encode()).hexdigest())

bad = 0


def say(ok, name, out=""):
    global bad
    if not ok:
        bad += 1
        print(f"FAIL  {name}")
        if out:
            print("      " + "\n      ".join(out.strip().splitlines()[:12]))
    else:
        print(f"pass  {name}")


def run_check(source, files):
    """Run a copy of check.py (source) against a tree of files {relative path: content}."""
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        (tmp / "check.py").write_text(source)
        for rel, content in files.items():
            p = tmp / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(content)
        r = subprocess.run(
            [sys.executable, "-I", str(tmp / "check.py"), "--root", str(tmp)],
            capture_output=True, text=True,
        )
        return r.returncode, r.stdout + r.stderr


def without(source, old, new=""):
    """The source with one protection taken out: the control."""
    assert old in source, f"control: {old!r} not in check.py"
    return source.replace(old, new, 1)


GOOD_CI = """\
name: ci
on:
  pull_request:
    types: [opened, ready_for_review]
permissions: { contents: read }
defaults: { run: { working-directory: snowglob } }
jobs:
  lint:
    runs-on: ubuntu-latest
    timeout-minutes: 15
    steps:
      - uses: actions/checkout@d23441a48e516b6c34aea4fa41551a30e30af803
      - run: scripts/check.sh fast
      - run: cat packaging/toolchain
"""

GOOD_NIGHT = """\
name: night
on:
  schedule:
    - cron: "0 3 * * *"
  workflow_dispatch:
permissions: { contents: read }
defaults: { run: { working-directory: snowglob } }
jobs:
  proofs:
    runs-on: ubuntu-latest
    timeout-minutes: 120
    steps:
      - uses: actions/checkout@d23441a48e516b6c34aea4fa41551a30e30af803
      - run: verify/tools.sh
      - run: python3 -I verify/heart.py
"""

# A small tree that the good workflows' references resolve against.
GOOD_TREE = {
    "workflows/ci.yml": GOOD_CI,
    "workflows/night.yml": GOOD_NIGHT,
    "snowglob/scripts/check.sh": "#!/bin/sh\n",
    "snowglob/packaging/toolchain": "1.97.0\n",
    "snowglob/verify/tools.sh": "#!/bin/sh\n",
    "snowglob/verify/heart.py": "#!/usr/bin/env python3\n",
}

# ---- the real files, checked where they lie -----------------------------------
r = subprocess.run([sys.executable, "-I", str(CHECK)], capture_output=True, text=True)
say(r.returncode == 0, "the real files pass", r.stdout + r.stderr)

# ---- each fault is caught ----------------------------------------------------
rc, out = run_check(SOURCE, {**GOOD_TREE, "workflows/ci.yml": "name: [unclosed"})
say(rc != 0 and "ci.yml" in out, "YAML that does not parse is caught", out)

rc, out = run_check(SOURCE, {**GOOD_TREE, "workflows/ci.yml": GOOD_CI + "      - run: scripts/no-such-script.sh\n"})
say(rc != 0 and "no-such-script" in out, "a run: path that does not exist is caught", out)

rc, out = run_check(SOURCE, {**GOOD_TREE, "workflows/ci.yml": GOOD_CI.replace("ubuntu-latest", PRIVATE)})
say(rc != 0 and "private runner" in out, "the private runner's name is caught", out)

rc, out = run_check(SOURCE, {**GOOD_TREE, "workflows/ci.yml": GOOD_CI + f"      - run: echo {PRIVATE}\n"})
say(rc != 0 and "private runner" in out, "the private runner's name in a run: is caught", out)

rc, out = run_check(SOURCE, {**GOOD_TREE, "workflows/night.yml": GOOD_NIGHT.replace("runs-on: ubuntu-latest", "runs-on: my-own-runner")})
say(rc != 0 and "ubuntu-latest" in out, "a runner that is not ubuntu-latest is caught", out)

rc, out = run_check(SOURCE, {**GOOD_TREE, "workflows/ci.yml": GOOD_CI.replace("timeout-minutes: 15", "timeout-minutes: 400")})
say(rc != 0 and "timeout-minutes" in out, "a job over 6 hours is caught", out)

rc, out = run_check(SOURCE, {k: v for k, v in GOOD_TREE.items() if k != "workflows/night.yml"})
say(rc != 0 and "night.yml" in out, "a missing workflow is caught", out)

rc, out = run_check(SOURCE, {**GOOD_TREE, "workflows/ci.yml": GOOD_CI + "      - run: arch/faults/roots.sh xcc\n"})
say(rc != 0 and "arch/" in out, "a run: that names arch/ is caught", out)

# ---- controls: without the protection, the fault gets through -----------------
# The constant is changed, so both places that look for the name look for another.
rc, out = run_check(
    without(SOURCE, hashlib.sha256(PRIVATE.encode()).hexdigest(), hashlib.sha256(b"no-such-runner").hexdigest()),
    {**GOOD_TREE, "workflows/ci.yml": GOOD_CI + f"      - run: echo {PRIVATE}\n"},
)
say(rc == 0, "control: the runner name gets through without its check", out)

rc, out = run_check(
    without(SOURCE, "if runs != PUBLIC_RUNNER:", "if False:"),
    {**GOOD_TREE, "workflows/night.yml": GOOD_NIGHT.replace("runs-on: ubuntu-latest", "runs-on: my-own-runner")},
)
say(rc == 0, "control: a wrong runner gets through without its check", out)

rc, out = run_check(
    without(SOURCE, "if not (snowglob / p).exists():", "if False:"),
    {**GOOD_TREE, "workflows/ci.yml": GOOD_CI + "      - run: scripts/no-such-script.sh\n"},
)
say(rc == 0, "control: a missing path gets through without its check", out)

print("ALL AS EXPECTED" if not bad else f"{bad} FAILED")
sys.exit(bad != 0)
