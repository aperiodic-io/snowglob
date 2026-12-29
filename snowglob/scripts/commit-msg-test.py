#!/usr/bin/env python3
"""Tests of commit-msg.py, the one check of the commit convention (CONTRIBUTING.md, "Commit messages") that the hook, the queue and CI share.

  commit-msg-test.py

Each rule has a message that breaks only it and must be refused naming that rule; good messages and git's own (merges, reverts, fixup!)
must pass. The hook is tried in a repository of its own: a bad message must not become a commit, a good one must. Its control is the same
commit without the hook, which must go through: else the hook would seem to work because git refused for another reason."""
import os, re, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
CHECK = os.path.join(HERE, "commit-msg.py")
sys.path.insert(0, HERE)
bad = 0


def say(ok, what, why=""):
    global bad
    bad += not ok
    print(f"{'ok   ' if ok else 'WRONG'} {what}" + (f": {why}" if why else ""), flush=True)


try:
    import importlib.util
    spec = importlib.util.spec_from_file_location("commit_msg", CHECK)
    cm = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(cm)
except (FileNotFoundError, OSError) as e:
    print(f"WRONG commit-msg.py is not there: {e}")
    sys.exit(1)

GOOD = [
    "fix(crystal): refuse MADV_DONTFORK with EINVAL",
    # A subject may be as long as it needs.
    "fix(crystal): " + "refuse a call " * 8,
    "docs(agents): adopt the Angular commit convention",
    "chore(clearances): bundle 2 by a review against 21ebbfed",
    "merge(queue): join fd2cbbb2: notice a path put together at run time",
    "refactor: move the books of a machine into one place",
    "feat(base-server): pause a session\n\nWhat and why.\n\nCo-Authored-By: Somebody <a@b>",
    "ci(queue): rerun a control that fails once\n\nBody line.",
    "test(tests): need a second run when the first is late",
    'Revert "fix(crystal): refuse MADV_DONTFORK with EINVAL"\n\nThis reverts commit 0123456789abcdef.',
    "revert: fix(crystal): refuse MADV_DONTFORK with EINVAL\n\nThis reverts commit 0123456789abcdef.",
    "fixup! fix(crystal): refuse MADV_DONTFORK with EINVAL",
    "squash! anything at all",
    "fix(crystal): refuse a call\n# Please enter the commit message for your changes.\n#\n",
]
# Each breaks one rule, which the answer must name.
BAD = [
    ("queue.py: a rerun that says NOT RUN is no pass", "form"),
    ("Handover of the integration, 28 December", "form"),
    ("fixes(crystal): refuse a call", "type"),
    ("fix(kernel): refuse a call", "scope"),
    ("fix(crystal) refuse a call", "form"),
    ("fix(crystal):refuse a call", "form"),
    ("fix(): refuse a call", "form"),
    ("fix(crystal): ", "subject"),
    ("fix(crystal): Refuse a call", "lower case"),
    ("fix(crystal): refuse a call.", "full stop"),
    ("fix(crystal): refused a call", "imperative"),
    ("fix(crystal): refusing a call", "imperative"),
    ("fix(crystal): refuse a call\nthe body right below", "blank line"),
    ("", "empty"),
    ("# only a comment\n", "empty"),
]
for m in GOOD:
    p = cm.problems(m)
    say(not p, f"good: {m.splitlines()[0] if m else '(empty)'!r}", "; ".join(p))

# git's own subjects pass only when they are true (a review, 28 December): a merge only with more than one parent, a revert only with
# git's line in the body, and fixup!, squash!, amend! only before they are folded away, never in a range that lands. A stored message keeps
# its # lines: only the hook's file has git's comments in it.
TRUE = [
    (dict(message="Merge origin/main into topic/issue-96", parents=2), "a merge with two parents"),
    (dict(message="Merge branch 'x' of https://example.com/r into y", parents=3), "a merge with three parents"),
    (dict(message="merge(queue): join fd2cbbb2: notice a path", parents=2), "the queue's join, two parents"),
    (dict(message='Revert "fix(crystal): x"\n\nThis reverts commit 0123456789abcdef.', final=True), "a revert, git's line in its body, in a range"),
    (dict(message="fixup! fix(crystal): x"), "fixup! in the hook, before a rebase folds it"),
    (dict(message="fix(crystal): refuse a call\n\n#1 is the issue", stored=True), "a stored body line that begins with #"),
]
UNTRUE = [
    (dict(message="Merge origin/main into topic/issue-96", parents=1), "form", "Merge with one parent"),
    (dict(message="Merge origin/main into topic/issue-96"), "form", "Merge, parents not said, so one"),
    (dict(message='Revert "fix(crystal): x"'), "form", "Revert without git's line"),
    (dict(message='Revert "fix(crystal): x"\n\nIt was wrong.'), "form", "Revert with another body"),
    (dict(message="fixup! fix(crystal): x", final=True), "fold", "fixup! in a range that lands"),
    (dict(message="squash! anything", final=True), "fold", "squash! in a range that lands"),
    (dict(message="amend! fix(crystal): x", final=True), "fold", "amend! in a range that lands"),
    (dict(message="# Fixed a thing\n\nfix(crystal): refuse a call", stored=True), "form", "a stored first line that begins with #"),
]
for k, what in TRUE:
    p = cm.problems(**k)
    say(not p, f"true: {what}", "; ".join(p))
for k, rule, what in UNTRUE:
    p = cm.problems(**k)
    say(any(rule in x for x in p), f"untrue, {rule}: {what}", "; ".join(p) or "let through")
for m, rule in BAD:
    p = cm.problems(m)
    say(any(rule in x for x in p), f"bad, {rule}: {m.splitlines()[0] if m.strip() else repr(m)!r}", "; ".join(p) or "let through")

# The lists are CONTRIBUTING.md's: a type or scope added there and not here, or here and not there, is found.
agents = open(os.path.join(HERE, "..", "..", "CONTRIBUTING.md")).read()
part = agents[agents.index("## Commit messages"):]
line = lambda word: next(l for l in part.splitlines() if l.startswith(f"* **{word}**"))
types = set(re.findall(r"`(\w+)`", line("type").split(":", 1)[1]))
scopes = set(re.findall(r"`([\w-]+)`", line("scope").split(":", 1)[1]))
say(types == set(cm.TYPES), "the types are CONTRIBUTING.md's", f"only there {sorted(types - set(cm.TYPES))}, only here {sorted(set(cm.TYPES) - types)}")
say(scopes == set(cm.SCOPES), "the scopes are CONTRIBUTING.md's", f"only there {sorted(scopes - set(cm.SCOPES))}, only here {sorted(set(cm.SCOPES) - scopes)}")


# As a program: the exit code, and the rule in what it says.
def run(*args, stdin=None):
    return subprocess.run([sys.executable, "-I", CHECK, *args], input=stdin, capture_output=True, text=True)


with tempfile.TemporaryDirectory() as d:
    f = os.path.join(d, "MSG")
    open(f, "w").write("Fixed a thing.\n")
    r = run(f)
    say(r.returncode == 1 and "form" in r.stderr, "the program refuses a bad message with exit 1, naming the rule", f"{r.returncode} {r.stderr.strip()[:200]}")
    open(f, "w").write("fix(crystal): refuse a call\n")
    r = run(f)
    say(r.returncode == 0, "the program passes a good message with exit 0", f"{r.returncode} {r.stderr.strip()[:200]}")

    # The hook, in a repository of its own, installed by install-hooks.sh from a copy of the scripts.
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    env.update(GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_SYSTEM="/dev/null", GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@localhost",
               GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@localhost")
    repo = os.path.join(d, "repo")
    git = lambda *a, **k: subprocess.run(["git", "-C", repo, *a], env=env, capture_output=True, text=True, **k)
    os.makedirs(os.path.join(repo, "snowglob", "scripts"))
    subprocess.run(["git", "init", "-q", repo], env=env, check=True)
    for s in ("install-hooks.sh", "lib.sh", "commit-msg.py"):
        open(os.path.join(repo, "snowglob", "scripts", s), "w").write(open(os.path.join(HERE, s)).read())
        os.chmod(os.path.join(repo, "snowglob", "scripts", s), 0o755)
    r = subprocess.run(["bash", os.path.join(repo, "snowglob", "scripts", "install-hooks.sh")], env=env, capture_output=True, text=True)
    hooks = git("rev-parse", "--path-format=absolute", "--git-path", "hooks").stdout.strip()
    say(r.returncode == 0 and os.access(os.path.join(hooks, "commit-msg"), os.X_OK) and os.path.exists(os.path.join(hooks, "pre-push")),
        "install-hooks.sh installs the commit-msg hook beside pre-push", f"{r.returncode} {r.stdout.strip()} {r.stderr.strip()}"[:300])
    open(os.path.join(repo, "a"), "w").write("a")
    git("add", "a")
    r = git("commit", "-q", "-m", "Fixed a thing.")
    say(r.returncode != 0 and "form" in r.stderr and git("rev-parse", "-q", "--verify", "HEAD").returncode != 0,
        "the hook refuses a bad message, and no commit is made", f"{r.returncode} {r.stderr.strip()[:200]}")
    r = git("commit", "-q", "--no-verify", "-m", "Fixed a thing.")
    say(r.returncode == 0, "control: the same commit without the hook goes through", f"{r.returncode} {r.stderr.strip()[:200]}")
    open(os.path.join(repo, "a"), "w").write("b")
    git("add", "a")
    r = git("commit", "-q", "-m", "fix(crystal): refuse a call")
    say(r.returncode == 0, "the hook lets a good message through", f"{r.returncode} {r.stderr.strip()[:200]}")
    # A range: a bad message in a pinned branch from before the convention is let through, one made after it is not. Which commits are
    # old is the pinned list's (commit-msg-before.txt), not the committer's clock, which anybody sets (a review, 28 December): a commit
    # that says it is old but is reached by no pin is refused. The control is the same old commit with the list emptied: then it must
    # be refused, else the range would pass for another reason.
    base = git("rev-parse", "HEAD").stdout.strip()
    old = {**env, "GIT_COMMITTER_DATE": "@1798000000 +0000", "GIT_AUTHOR_DATE": "@1798000000 +0000"}
    open(os.path.join(repo, "a"), "w").write("c")
    git("add", "a")
    subprocess.run(["git", "-C", repo, "commit", "-q", "--no-verify", "-m", "Fixed a thing before the convention."], env=old, check=True)
    pinned = git("rev-parse", "HEAD").stdout.strip()
    pins = os.path.join(repo, "snowglob", "scripts", "commit-msg-before.txt")
    open(pins, "w").write(f"# a comment\n{pinned} the branch as it was\n{'f' * 40} not in this clone, so it reaches nothing\n")
    inside = lambda *a: subprocess.run([sys.executable, "-I", os.path.join(repo, "snowglob", "scripts", "commit-msg.py"), *a], cwd=repo,
                                       env=env, capture_output=True, text=True)
    r = inside("--commits", f"{base}..HEAD")
    say(r.returncode == 0 and "1 of them from before" in r.stdout, "a range: a bad message in a pinned branch is let through",
        f"{r.returncode} {r.stdout.strip()[:200]}")
    open(pins, "w").write("")
    r = inside("--commits", f"{base}..HEAD")
    say(r.returncode == 1 and "form" in r.stdout, "control: the same old commit, with no pin, is refused", f"{r.returncode} {r.stdout.strip()[:200]}")
    open(pins, "w").write(f"{pinned}\n")
    base2 = pinned
    open(os.path.join(repo, "a"), "w").write("c2")
    git("add", "a")
    subprocess.run(["git", "-C", repo, "commit", "-q", "--no-verify", "-m", "Fixed a thing, claiming to be old."], env=old, check=True)
    r = inside("--commits", f"{base2}..HEAD")
    say(r.returncode == 1 and "claiming to be old" in r.stdout, "a range: a commit with an old clock that no pin reaches is refused",
        f"{r.returncode} {r.stdout.strip()[:200]}")
    # git's subjects in a range: a merge that is one passes, a Merge subject on one parent and a fixup! are refused.
    base3 = git("rev-parse", "HEAD").stdout.strip()
    git("checkout", "-q", "-b", "side")
    open(os.path.join(repo, "s"), "w").write("s")
    git("add", "s")
    git("commit", "-q", "-m", "fix(crystal): change a side")
    git("checkout", "-q", "-")
    open(os.path.join(repo, "a"), "w").write("c3")
    git("add", "a")
    git("commit", "-q", "-m", "fix(crystal): change a main")
    r = git("merge", "-q", "--no-ff", "side", "-m", "Merge branch 'side'")
    say(r.returncode == 0, "the hook lets a true merge through", f"{r.returncode} {r.stderr.strip()[:200]}")
    r = inside("--commits", f"{base3}..HEAD")
    say(r.returncode == 0, "a range: a true merge passes", f"{r.returncode} {r.stdout.strip()[:200]}")
    open(os.path.join(repo, "a"), "w").write("c4")
    git("add", "a")
    r = git("commit", "-q", "-m", "Merge branch 'nothing'")
    say(r.returncode != 0 and "form" in r.stderr, "the hook refuses a Merge subject on a commit with one parent", f"{r.returncode} {r.stderr.strip()[:200]}")
    git("commit", "-q", "--no-verify", "-m", "Merge branch 'nothing'")
    git("commit", "-q", "--allow-empty", "--no-verify", "-m", "fixup! fix(crystal): change a main")
    r = inside("--commits", f"{base3}..HEAD")
    say(r.returncode == 1 and "nothing" in r.stdout and "fold" in r.stdout, "a range: a Merge subject on one parent and a fixup! are refused",
        f"{r.returncode} {r.stdout.strip()[:300]}")
    git("commit", "-q", "--allow-empty", "--no-verify", "-m", "# not a comment in a stored message\n\nfix(crystal): refuse a call", "--cleanup=verbatim")
    r = inside("--commits", "HEAD~1..HEAD")
    say(r.returncode == 1 and "form" in r.stdout, "a range: a stored subject that begins with # is not dropped", f"{r.returncode} {r.stdout.strip()[:200]}")
    open(os.path.join(repo, "a"), "w").write("d")
    git("add", "a")
    git("commit", "-q", "--no-verify", "-m", "Fixed a thing after it.")
    r = inside("--commits", f"{base}..HEAD")
    say(r.returncode == 1 and "Fixed a thing after it" in r.stdout and "before the convention" not in r.stdout.split("problems")[0].split("commits,")[0],
        "a range: a bad message made after the convention is refused", f"{r.returncode} {r.stdout.strip()[:200]}")
    # A crate's name from before the rename: the hook refuses it, a range takes it, but no other scope that isn't one.
    base = git("rev-parse", "HEAD").stdout.strip()
    open(os.path.join(repo, "a"), "w").write("e")
    git("add", "a")
    r = git("commit", "-q", "-m", "fix(linux): refuse a call")
    say(r.returncode != 0 and "scope" in r.stderr, "the hook refuses the former name of a crate", f"{r.returncode} {r.stderr.strip()[:200]}")
    git("commit", "-q", "--no-verify", "-m", "fix(linux): refuse a call")
    r = inside("--commits", f"{base}..HEAD")
    say(r.returncode == 0, "a range: the former name of a crate is let through", f"{r.returncode} {r.stdout.strip()[:200]}")
    open(os.path.join(repo, "a"), "w").write("f")
    git("add", "a")
    git("commit", "-q", "--no-verify", "-m", "fix(kernel): refuse a call")
    r = inside("--commits", f"{base}..HEAD")
    say(r.returncode == 1 and "kernel" in r.stdout, "a range: control, another scope that isn't one is refused", f"{r.returncode} {r.stdout.strip()[:200]}")
    r = subprocess.run(["bash", os.path.join(repo, "snowglob", "scripts", "install-hooks.sh"), "--remove"], env=env, capture_output=True, text=True)
    say(r.returncode == 0 and not os.path.exists(os.path.join(hooks, "commit-msg")) and not os.path.exists(os.path.join(hooks, "pre-push")),
        "install-hooks.sh --remove takes both away", f"{r.returncode} {r.stdout.strip()}"[:200])

print("ALL AS EXPECTED" if not bad else f"{bad} WRONG")
sys.exit(bad != 0)
