#!/usr/bin/env python3
"""The commit convention of CONTRIBUTING.md ("Commit messages"), in one place: the commit-msg hook, the queue and CI all ask this.

  commit-msg.py FILE           the hook: FILE holds the message; git's comment lines (#) are left out
  commit-msg.py --commits A..B every commit of a range, each by its hash (CI, the queue); those of the branches pinned in
                               commit-msg-before.txt, made before the convention, are let through

Exit 0 when every message keeps the convention, 1 when one doesn't, with the rule it breaks; 2 for wrong use. git's own subjects pass
when they are true: `Merge ...` with more than one parent, `Revert "..."` with git's "This reverts commit" in the body, and `fixup!`,
`squash!`, `amend!` only in the hook, since a rebase folds them away before anything lands. As a module: problems(message, ...)."""
import os, re, subprocess, sys

# The lists of CONTRIBUTING.md; commit-msg-test.py finds it when they part.
TYPES = "feat fix docs style refactor perf test build ci chore revert merge".split()
SCOPES = ("flake flurry fs crystal net dome pk base-server storage mold scene glint seal base-edge base-sched sdk python mcp console queue verify tests docs "
          "agents clearances").split()
# The crates' names until 28 December 2026 (docs/NAMES.md). In a range (--commits) they are let through, so that branches from before the
# rename need no new history; the hook, which sees new messages only, refuses them.
FORMER = "mem engine linux walls server oci template say wire edge sched".split()
# The convention holds from 714f9538 (28 December 2026, 10:27:10 UTC) on. The commits of branches that were in flight then are let
# through as they are, so that they need no new history: those that a tip in this list reaches. The list, not the committer's clock, says
# what is old, since anybody sets that clock (a review, 28 December).
BEFORE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "commit-msg-before.txt")
FORM = re.compile(r"(?P<type>[a-z]+)(?:\((?P<scope>[a-z0-9-]+)\))?: (?P<subject>.*)")
# What a rebase folds away (--autosquash), so that it never lands.
FOLD = ("fixup! ", "squash! ", "amend! ")
# Words that end like a past or a gerund and are imperative all the same.
STILL = {"need", "seed", "feed", "embed", "shed", "speed", "proceed", "exceed", "succeed", "bring", "ring", "ping", "string", "sing"}


def problems(message, former=(), parents=1, stored=False, final=False):
    """What is wrong with one message, by the rule it breaks; empty when nothing is. parents: of the commit; stored: the message as git
    keeps it, whose # lines are text, not the hook's comments; final: in a range that lands, where nothing is folded any more."""
    lines = [l.rstrip() for l in message.splitlines() if stored or not l.startswith("#")]
    while lines and not lines[-1]:
        lines.pop()
    if not lines or not lines[0]:
        return ["empty: the first line, the subject, is missing"]
    head, out = lines[0], []
    if len(lines) > 1 and lines[1]:
        out.append("blank line: the subject must be followed by a blank line, then the body")
    if head.startswith("Merge ") and parents > 1:
        return out
    if head.startswith('Revert "') and any(l.startswith("This reverts commit ") for l in lines[1:]):
        return out
    if head.startswith(FOLD):
        return out + [f"fold: {head.split()[0]} is folded away by git rebase --autosquash before it lands"] if final else out
    m = FORM.fullmatch(head)
    if not m:
        return out + [f"form: the subject must read `type(scope): subject`, not {head[:60]!r}"]
    if m["type"] not in TYPES:
        out.append(f"type: {m['type']!r} is not one of {', '.join(TYPES)}")
    if m["scope"] is not None and m["scope"] not in (*SCOPES, *former):
        out.append(f"scope: {m['scope']!r} is not one of {', '.join(SCOPES)}; or leave it out")
    s = m["subject"].strip()
    if not s:
        return out + ["subject: nothing after the colon"]
    if s[0].isupper():
        out.append(f"lower case: the subject begins with {s[0]!r}")
    if s.endswith("."):
        out.append("full stop: the subject ends with a full stop")
    word = re.match(r"[a-z]+", s)
    if word and word[0] not in STILL and (word[0].endswith("ed") or word[0].endswith("ing")) and m["type"] not in ("revert", "merge"):
        out.append(f"imperative: the subject begins with {word[0]!r}; say what the commit does, as an order (fix, not fixed)")
    return out


def pins(git=("git",), path=BEFORE):
    """The pinned tips that this clone has; one that it lacks reaches nothing, so that its commits are checked."""
    try:
        words = [l.split()[0] for l in open(path, encoding="utf-8") if l.strip() and not l.startswith("#")]
    except FileNotFoundError:
        return []
    return [w for w in words if subprocess.run([*git, "cat-file", "-e", f"{w}^{{commit}}"], capture_output=True).returncode == 0]


def fresh(rng, git=("git",)):
    """The commits of a range that no pinned tip reaches: those that keep the convention, oldest first."""
    return subprocess.run([*git, "rev-list", "--reverse", rng, "--not", *pins(git)], capture_output=True, text=True, check=True).stdout.split()


def hook_parents(git=("git",)):
    """In the hook: a commit that ends a merge has MERGE_HEAD beside it, one line per other parent."""
    d = subprocess.run([*git, "rev-parse", "--git-path", "MERGE_HEAD"], capture_output=True, text=True).stdout.strip()
    try:
        return 1 + len([l for l in open(d) if l.strip()])
    except OSError:
        return 1


def main(argv):
    if len(argv) == 2 and not argv[1].startswith("-"):
        p = problems(open(argv[1], encoding="utf-8", errors="replace").read(), parents=hook_parents())
        for x in p:
            print(f"commit-msg: {x}", file=sys.stderr)
        if p:
            print("commit-msg: the convention is in CONTRIBUTING.md, \"Commit messages\"; git commit --no-verify skips this once", file=sys.stderr)
        return 1 if p else 0
    if len(argv) == 3 and argv[1] == "--commits":
        revs = subprocess.run(["git", "rev-list", "--reverse", argv[2]], capture_output=True, text=True, check=True).stdout.split()
        new = fresh(argv[2])
        bad, old = 0, len(revs) - len(new)
        for c in new:
            msg = subprocess.run(["git", "cat-file", "commit", c], capture_output=True, text=True, check=True).stdout
            head, _, msg = msg.partition("\n\n")
            n = sum(l.startswith("parent ") for l in head.splitlines())
            for x in problems(msg, FORMER, parents=n, stored=True, final=True):
                bad += 1
                print(f"{c[:8]} {msg.splitlines()[0][:60] if msg.strip() else ''!r}: {x}")
        print(f"{len(revs)} commits, {old} of them from before the convention, {bad} problems")
        return 1 if bad else 0
    print(__doc__.split("\n\n")[1], file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
