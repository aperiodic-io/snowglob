#!/usr/bin/env python3
"""What a join has lost: lost-lines.py FINAL BRANCH... [--since REV] [--in PATH]...

For each BRANCH: the lines its commits added below PATH (snowglob/crates and snowglob/tests), that are still there at the branch's own tip and are
in FINAL less often or not at all. A merge that takes the other side of a file drops a repair without a conflict anybody remembers; this shows it, by commit.
Compared without white space and across files, so moved or reformatted lines are no hits. A hit is a question, not a fault: the line may have
been replaced on purpose. The exit status is 1 if there is any hit. SINCE: where to begin, by default the merge base with FINAL's first parents."""
import argparse, re, subprocess, sys
a = argparse.ArgumentParser(); a.add_argument("final"); a.add_argument("branch", nargs="+"); a.add_argument("--since"); a.add_argument("--in", dest="where", action="append")
a = a.parse_args(); where = a.where or ["snowglob/crates", "snowglob/tests"]
top = subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip()
git = lambda *x: subprocess.run(["git", "-C", top, *x], check=True, capture_output=True, text=True, errors="replace").stdout
squeeze = lambda s: re.sub(r"\s+|,(?=\s*[)\]}])", "", s)
def tree(rev):
    out = git("grep", "-h", "-I", "-e", "", rev, "--", *where)
    # Without line ends too: a formatter splits and joins lines.
    return squeeze(re.sub(r",(\s*)([)\]}])", r"\1\2", out))
final, bad = tree(a.final), 0
for b in a.branch:
    tip = tree(b); since = a.since or git("merge-base", a.final + "^1", b).strip()
    for c in git("rev-list", "--reverse", "--no-merges", f"{since}..{b}", "--", *where).split():
        file, hits = "", []
        for l in git("show", "--format=", "--unified=0", c, "--", *where).splitlines():
            if l.startswith("+++ "): file = l[6:]
            elif l.startswith("+"):
                s = squeeze(re.sub(r",(\s*)([)\]}])", r"\1\2", l[1:])).rstrip(",")
                if len(s) >= 12 and s in tip and final.count(s) < tip.count(s): hits.append((file, l[1:].strip()))
        if hits:
            bad += 1; print(f"\n{b}: {git('log', '-1', '--format=%h %s', c).strip()}: {len(hits)} lines")
            for f, l in hits: print(f"    {f}: {l[:170]}")
print(f"\n{bad} commits with lines that are not in {a.final}"); sys.exit(bad != 0)
