#!/usr/bin/env python3
"""The static checks of the public workflows, which run nowhere yet (README.md).

  check.py [--root DIR]

DIR holds workflows/ and snowglob/; default: this file's own folder in the repository
(snowglob/packaging/public-ci/), where workflows/ lies beside it and snowglob/ is three levels up.

Checked, without running anything of the workflows:
  * every .yml in workflows/ parses as YAML, and both ci.yml and night.yml are there;
  * every path a run: step names exists in the tree (against snowglob/, the working-directory);
  * the private runner's name stands in no file, and every job runs on ubuntu-latest;
  * every job has a timeout-minutes of at most 360 (6 hours).

Exit status: 0 if all hold, 1 if one fails. The name of each fault is printed.
"""
import argparse
import hashlib
import re
import sys
from pathlib import Path

try:
    import yaml
except ImportError:
    yaml = None

# The private runner's name by its SHA-256: the name itself must stand in no exported file, this one included.
PRIVATE_RUNNER_SHA256 = "44cc810e7715371f86c4257257f041452337ecd57b4661577cacf032e7527625"
PUBLIC_RUNNER = "ubuntu-latest"
MAX_MINUTES = 360
WORKFLOWS = ("ci.yml", "night.yml")
# The folders of snowglob/ that a run: step can name. arch/ is private and must not appear.
TOP = ("scripts", "packaging", "tests", "verify", "crates", "sdk", "python", "mcp", "console",
       "docs", "bench", "fuzz", "compat", "node", "postgres", "runtimes", "testkit", "arch")
PATH_RE = re.compile(r"(?<![\w/.-])((?:" + "|".join(TOP) + r")/[\w./-]+)")

bad = 0


def fault(name, out=""):
    global bad
    bad += 1
    print(f"FAIL  {name}" + (f": {out}" if out else ""))


def paths_of(run):
    """The repo-relative paths a run: block names, without variables, URLs and GitHub expressions."""
    run = re.sub(r"\$\{\{[^}]*\}\}", " ", run)
    run = re.sub(r"\$\w+|\$\{[^}]*\}", " ", run)
    found = set()
    for m in PATH_RE.finditer(run):
        p = m.group(1).rstrip(".")
        if p.startswith("arch/"):
            fault("a run: names arch/, which stays private", p)
        found.add(p)
    return found


def names_private(text):
    """Whether a word of `text` is the private runner's name."""
    return any(hashlib.sha256(w.encode()).hexdigest() == PRIVATE_RUNNER_SHA256 for w in set(re.findall(r"[\w.-]+", text)))


def check_workflow(path, snowglob):
    name = path.name
    text = path.read_text()
    if names_private(text):
        fault(f"{name}: the private runner's name stands in it")
    if yaml is None:
        fault(f"{name}: no yaml module to parse it with")
        return
    try:
        doc = yaml.safe_load(text)
    except yaml.YAMLError as e:
        fault(f"{name}: does not parse as YAML", str(e).splitlines()[0] if str(e) else "?")
        return
    if not isinstance(doc, dict) or "jobs" not in doc:
        fault(f"{name}: no jobs")
        return
    for job, spec in doc["jobs"].items():
        if not isinstance(spec, dict):
            continue
        runs = spec.get("runs-on", "")
        if runs != PUBLIC_RUNNER:
            fault(f"{name}: job {job} runs on {runs!r}, not {PUBLIC_RUNNER}")
        timeout = spec.get("timeout-minutes", 0)
        if not isinstance(timeout, int) or timeout < 1 or timeout > MAX_MINUTES:
            fault(f"{name}: job {job} has timeout-minutes {timeout!r}, not 1..{MAX_MINUTES}")
        for step in spec.get("steps", []):
            if not isinstance(step, dict) or "run" not in step:
                continue
            for p in paths_of(str(step["run"])):
                if not (snowglob / p).exists():
                    fault(f"{name}: job {job} names {p}, which is not in the tree")


def main():
    here = Path(__file__).resolve().parent
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=None,
                    help="folder holding workflows/ and snowglob/; default: derived from this file's place")
    a = ap.parse_args()
    if a.root:
        root = Path(a.root)
        wf, snowglob = root / "workflows", root / "snowglob"
        scan = root
    else:
        wf = here / "workflows"
        snowglob = here.parent.parent
        scan = here
    for name in WORKFLOWS:
        if not (wf / name).is_file():
            fault(f"workflows/{name} is missing")
    if wf.is_dir():
        for f in sorted(wf.glob("*.yml")):
            check_workflow(f, snowglob)
    # The private runner's name in no file the export copies: the whole public-ci folder.
    if scan.is_dir():
        for f in sorted(scan.rglob("*")):
            if f.is_file() and f.suffix in (".yml", ".sh", ".py", ".md") and f.name not in ("check.py", "check-test.py"):
                if names_private(f.read_text()):
                    fault(f"{f.name}: the private runner's name stands in it")
    print("ALL AS EXPECTED" if not bad else f"{bad} FAILED")
    return bad != 0


if __name__ == "__main__":
    sys.exit(main())
