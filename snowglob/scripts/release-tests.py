#!/usr/bin/env python3
"""The verdict of `check.sh release` on the logs of its steps: did every test that a release needs run and pass?

    release-tests.py check LIST LOG...   exit 1 with each complaint
    release-tests.py write LIST          the list anew from the tree (builds all tests; runs none). Lines "-" and "not-here" are kept.

LIST has one line for each test, `TARGET SOURCE NAME` as cargo prints them (`abi tests/abi.rs some::test`).
  - TARGET SOURCE NAME # WHY    left out on purpose: not a test of its own (a measurement, a case that another test starts)
  not-here FILE # WHY           a file of tests that is not in this tree, so its NOT RUN lines don't count (check.sh reads it)
A release fails on: a listed test that did not pass; a test that was ignored, passed nowhere and has no "-" line; an ignored
known issue ("fails: ..."), "-" line or not; a test that passed and is not listed; a line that says "skipped"; no test at all.
Doc tests are not listed: their names are line numbers. NOT RUN lines are check.sh's own.
"""
import glob
import os
import re
import subprocess
import sys
import tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RUNNING = re.compile(r"^\s+Running (?:unittests )?(\S+) \((?:.*/)?([A-Za-z0-9_-]+)-[0-9a-f]{16}\)$")
IGNORED = re.compile(r"^test (\S+)(?: - should panic)? \.\.\. ignored(?:, (.*))?$")
KNOWN = re.compile(r"^fails\b|known (issue|failure|bug)", re.I)
SKIPPED = re.compile(r"^\s*(skipped|SKIPPED)[ :]")


def gated():
    """(package, features, target, source) of each test target that cargo builds only with features."""
    out = []
    for manifest in sorted(glob.glob(os.path.join(ROOT, "crates/*/Cargo.toml"))):
        with open(manifest, "rb") as f:
            m = tomllib.load(f)
        out += [(m["package"]["name"], t["required-features"], t["name"], t.get("path", f"tests/{t['name']}.rs"))
                for t in m.get("test", []) if t.get("required-features")]
    return out


def read_list(path):
    want, left_out, other = set(), {}, []
    with open(path) as f:
        for line in f:
            line = line.rstrip("\n")
            if line.startswith("- "):
                entry, _, why = line[2:].partition(" # ")
                left_out[entry] = why
            elif line.startswith("not-here "):
                other.append(line)
            elif line and not line.startswith("#"):
                want.add(line)
    return want, left_out, other


def read_logs(paths):
    """What passed, what was ignored (with the reason), and the lines that say something was skipped."""
    passed, ignored, skipped = set(), {}, []
    for path in paths:
        target, names = None, None
        with open(path, errors="replace") as f:
            for line in f:
                line = line.rstrip("\n")
                if SKIPPED.match(line):
                    skipped.append(f"{os.path.basename(path)}: {line.strip()[:160]}")
                if m := RUNNING.match(line):
                    target, names = f"{m[2]} {m[1]}", None
                elif line.lstrip().startswith("Doc-tests "):
                    target, names = None, None
                elif target is None:
                    continue
                elif m := IGNORED.match(line):
                    ignored[f"{target} {m[1]}"] = m[2] or ""
                # With --show-output the harness ends with the names of all that passed, whatever the tests printed before.
                elif line == "successes:":
                    names = []
                elif line.startswith("test result: "):
                    passed.update(f"{target} {n}" for n in names or [])
                    names = None
                elif names is not None and line:
                    m = re.fullmatch(r"    (\S+)(?: - should panic)?", line)
                    names = names + [m[1]] if m else None
    return passed, ignored, skipped


def check(list_path, logs):
    want, left_out, _ = read_list(list_path)
    passed, ignored, skipped = read_logs(logs)
    bad = [f"skipped: {s}" for s in skipped]
    if not passed:
        bad.append("no test passed in any log")
    if not want:
        bad.append(f"{list_path} lists no test")
    for package, features, target, source in gated():
        if not any(t.startswith(f"{target} {source} ") for t in want | set(left_out)):
            bad.append(f"no test of the target {target} {source} of {package} is in the list: it is built with {','.join(features)} only")
    bad += [f"expected, and did not pass (not run, ignored, renamed or matched by nothing): {t}" for t in sorted(want - passed)]
    for t, why in sorted(ignored.items()):
        if t in passed:
            continue
        if KNOWN.search(why):
            bad.append(f"ignored known issue: {t}: {why}")
        elif t not in left_out and t not in want:
            bad.append(f"ignored: {t}: {why or 'no reason given'}")
    bad += [f"passed, but is not in the list ({os.path.basename(list_path)}): {t}" for t in sorted(passed - want - set(left_out))]
    return bad


def names_in_tree():
    """`TARGET SOURCE NAME` of every test, ignored ones too: of the workspace, of each crate built with the feature hostile,
    and of each target that needs features."""
    builds = [["--workspace"]]
    for manifest in sorted(glob.glob(os.path.join(ROOT, "crates/*/Cargo.toml"))):
        with open(manifest, "rb") as f:
            m = tomllib.load(f)
        if "hostile" in m.get("features", {}):
            builds.append(["-p", m["package"]["name"], "--features", "hostile", "--target-dir", "target/hostile"])
    builds += [["-p", package, "--features", ",".join(features), "--test", target] for package, features, target, _ in gated()]
    names = set()
    for build in builds:
        cmd = ["cargo", "test", "--locked", "--release", "--no-run", *build]
        out = subprocess.run(cmd, cwd=ROOT, check=True, stderr=subprocess.PIPE, text=True).stderr
        for source, path in re.findall(r"^\s+Executable (?:unittests )?(\S+) \((.+)\)$", out, re.M):
            target = os.path.basename(path).rsplit("-", 1)[0]
            listed = subprocess.run([os.path.join(ROOT, path), "--list", "--format", "terse"], cwd=ROOT, check=True, capture_output=True, text=True).stdout
            names.update(f"{target} {source} {n.removesuffix(': test')}" for n in listed.splitlines() if n.endswith(": test"))
    return names


def write(list_path):
    _, left_out, other = read_list(list_path) if os.path.exists(list_path) else (set(), {}, [])
    names = names_in_tree()
    with open(list_path, "w") as f:
        f.write("# The tests that `scripts/check.sh release` expects to pass. Written by `scripts/release-tests.py write`, which keeps\n")
        f.write('# the lines "-" (left out on purpose) and "not-here" (a file that is not in this tree); those are edited by hand.\n')
        f.writelines(f"{line}\n" for line in other)
        f.writelines(f"- {t} # {why}\n" for t, why in sorted(left_out.items()) if t in names)
        f.writelines(f"{t}\n" for t in sorted(names - set(left_out)))


if __name__ == "__main__":
    if len(sys.argv) >= 3 and sys.argv[1] == "write":
        write(sys.argv[2])
    elif len(sys.argv) >= 3 and sys.argv[1] == "check":
        complaints = check(sys.argv[2], sys.argv[3:])
        for c in complaints:
            print(f"release: {c}")
        sys.exit(1 if complaints else 0)
    else:
        sys.exit(__doc__)
