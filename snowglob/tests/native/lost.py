#!/usr/bin/env python3
"""lost.py BEFORE NOW: what a merge has lost of a branch. BEFORE is the branch's last commit before the merge, NOW the state after it.
For each commit of the branch: lines it added that BEFORE still has and NOW has nowhere in the product, and lines it took out that NOW has again.
A line that was rewritten or renamed is listed too: read them, a list is no proof of a loss. Moved lines are found. Tests: look at test.sh by hand."""
import collections, re, subprocess, sys
OLD, NEW = ["snowglob/crates", "snowglob/arch/base", "snowglob/tests"], ["snowglob/crates", "snowglob/tests", "snowglob/scripts"]
CODE = re.compile(r"\.(rs|c|S|sh|h)$")
def git(*a): return subprocess.run(["git", "-C", TOP, *a], capture_output=True, text=True, errors="replace", check=True).stdout
def norm(l): return re.sub(r"\s+", "", l)
def lines(rev, paths):
    at = {}
    for f in filter(CODE.search, git("ls-tree", "-r", "--name-only", rev, "--", *paths).split("\n")):
        for l in git("show", f"{rev}:{f}").split("\n"): at.setdefault(norm(l), f)
    return at
TOP = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True).stdout.strip()
before, now = sys.argv[1:3]
old, new = lines(before, OLD), lines(now, NEW)
for c in git("log", "--first-parent", "--no-merges", "--format=%h %s", before, "--", *OLD).strip().split("\n"):
    h, s = c.split(" ", 1); f, put, out = None, [], []
    for l in git("show", "--format=", "-U0", h, "--", *OLD).split("\n"):
        if l.startswith(("--- ", "+++ ")): f = l[6:] if l[4:5] in "ab" else f
        elif f and CODE.search(f) and l[:1] in "+-" and len(norm(l)) > 12 and not norm(l[1:]).startswith("//"): (put if l[0] == "+" else out).append(l[1:])
    here = {norm(l) for l in put}
    gone = [l for l in put if norm(l) in old and norm(l) not in new]
    back = [l for l in out if norm(l) not in here and norm(l) not in old and norm(l) in new]
    if gone or back: print(f"\n## {h} {s[:90]}: {len(gone)} gone, {len(back)} back")
    for l in gone: print("  gone", l.strip()[:180])
    for l in back: print("  back", l.strip()[:150], "|", new[norm(l)])
