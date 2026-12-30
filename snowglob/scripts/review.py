#!/usr/bin/env python3
"""review.py: whether a pull request has the review it needs, for the CI job `review`.

A clearance covers the pull request's net change, not a commit: its key is the patch-id (`git patch-id --stable`) of
`git diff <merge-base with main>..<head>`, which is what the squash puts on main. A reviewer clears it with a comment on the
pull request that holds the line

    cleared <head> against <base> by review

A line for an older head H, against B, counts for the current head when the patch-id of merge-base(H, B)..H is the current
one: merging main in or rebasing keeps the clearance, a change of the pull request's own code needs a new line. An old head
that can't be fetched is named, and a new line is needed.

Only comments by the repository's OWNER, MEMBER or COLLABORATOR count (author_association); anybody can comment on a public
repository. Which changes need review at all: needs_review(), below. When none does, the check passes without a line.

    review.py --repo OWNER/NAME --pr N       in CI: GITHUB_TOKEN; prints the verdict, exit 1 if review is missing
    review.py --repo OWNER/NAME --pr N --status URL
                                             the same, and posts it as the commit status `review` on the pull request's head,
                                             with URL (the run) as its link; exit 0 unless the status can't be posted
    review.py --self-test                    the rules on made-up repositories and comments
"""
import json
import os
import re
import subprocess
import sys
import tempfile
import urllib.request

TRUSTED = {"OWNER", "MEMBER", "COLLABORATOR"}
LINE = re.compile(r"\bcleared ([0-9a-f]{7,40}) against ([0-9a-f]{7,40}) by review\b")
# Product code that a guest can reach: whoever writes it doesn't clear it (CONTRIBUTING.md, Security).
REVIEWED = ("dome", "flake", "flurry", "crystal", "fs", "storage", "net")


def git(cwd, *args, ok=False):
    p = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True)
    if p.returncode and not ok:
        raise RuntimeError(f"git {' '.join(args)}: {p.stderr.strip()}")
    return p.stdout if not p.returncode else None


def needs_review(path, removed, added):
    """Whether a change of this file, with these lines taken out and put in, needs review."""
    m = re.match(r"snowglob/crates/([^/]+)/(.*)", path)
    if not m or m.group(1) not in REVIEWED:
        return False
    rest = m.group(2)
    if rest.startswith(("tests/", "benches/", "examples/")) or rest.endswith(".md"):
        return False
    if path.endswith(".rs"):
        code = [l.strip() for l in removed + added]
        if all(not l or l.startswith("//") for l in code):
            return False  # comments and blank lines only
    return True


def changed(cwd, a, b):
    """{path: (removed, added)} of a..b."""
    out, path = {}, None
    for l in git(cwd, "diff", "--no-color", "--no-renames", "-U0", f"{a}..{b}").splitlines():
        if l.startswith("diff --git "):
            path = l.split(" b/", 1)[1]
            out[path] = ([], [])
        elif l.startswith("---") or l.startswith("+++"):
            continue
        elif l.startswith("-") and path:
            out[path][0].append(l[1:])
        elif l.startswith("+") and path:
            out[path][1].append(l[1:])
    return out


def what_needs(cwd, base, head):
    """The commits of base..head (without merges) that need review, with the files why."""
    need = []
    for c in git(cwd, "rev-list", "--no-merges", "--reverse", f"{base}..{head}").split():
        files = [p for p, (r, a) in changed(cwd, f"{c}^", c).items() if needs_review(p, r, a)]
        if files:
            need.append((c, files))
    return need


def patch_id(cwd, a, b):
    diff = git(cwd, "diff", "--no-color", f"{a}..{b}")
    if not diff:
        return None
    p = subprocess.run(["git", "patch-id", "--stable"], cwd=cwd, input=diff, capture_output=True, text=True, check=True)
    return p.stdout.split()[0] if p.stdout.strip() else None


def clearances(comments):
    """(head, base, who) of each line in a trusted comment; and what was left out, and why."""
    found, ignored = [], []
    for c in comments:
        who, assoc = (c.get("user") or {}).get("login", "?"), c.get("author_association", "NONE")
        lines = LINE.findall(c.get("body") or "")
        if not lines:
            continue
        if assoc not in TRUSTED:
            ignored.append(f"a line by {who} ({assoc}): only the owner, members and collaborators clear")
            continue
        found += [(h, b, who) for h, b in lines]
    return found, ignored


def resolve(cwd, sha, fetch):
    """The full hash of sha, fetching it if it isn't here; None if it can't be had."""
    full = git(cwd, "rev-parse", "--verify", "--quiet", f"{sha}^{{commit}}", ok=True)
    if not full and fetch:
        fetch(sha)
        full = git(cwd, "rev-parse", "--verify", "--quiet", f"{sha}^{{commit}}", ok=True)
    return full.strip() if full else None


def verdict(cwd, main, head, comments, fetch=None):
    """(passed, lines to print)."""
    base = git(cwd, "merge-base", main, head).strip()
    need = what_needs(cwd, base, head)
    if not need:
        return True, ["review: no commit of this pull request needs review"]
    say = ["review: these commits need review:"] + [f"  {c[:12]}: {', '.join(f)}" for c, f in need]
    want = patch_id(cwd, base, head)
    found, ignored = clearances(comments)
    say += [f"  ignored: {i}" for i in ignored]
    for h, b, who in found:
        hf, bf = resolve(cwd, h, fetch), resolve(cwd, b, fetch)
        if not hf or not bf:
            say.append(f"  {h} against {b} by {who}: {'the head' if not hf else 'the base'} can't be fetched; a new line is needed")
            continue
        mb = git(cwd, "merge-base", hf, bf, ok=True)
        if mb and patch_id(cwd, mb.strip(), hf) == want:
            same = "this head" if hf == git(cwd, "rev-parse", head).strip() else "the same net change"
            return True, say + [f"review: cleared by {who}, {h[:12]} against {b[:12]}: {same}"]
        say.append(f"  {h[:12]} against {b[:12]} by {who}: its net change is not this one; a new line is needed")
    head_full = git(cwd, "rev-parse", head).strip()
    return False, say + [f"review: MISSING: a comment by a reviewer with: cleared {head_full} against {base} by review"]


def api(path, token, data=None):
    req = urllib.request.Request(f"https://api.github.com/{path}", data=None if data is None else json.dumps(data).encode(),
                                 headers={"Accept": "application/vnd.github+json", "Authorization": f"Bearer {token}"})
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


def ci(repo, pr, status=None):
    token = os.environ["GITHUB_TOKEN"]
    p = api(f"repos/{repo}/pulls/{pr}", token)
    comments, page = [], 1
    while True:
        got = api(f"repos/{repo}/issues/{pr}/comments?per_page=100&page={page}", token)
        comments += got
        if len(got) < 100:
            break
        page += 1
    cwd, head = os.getcwd(), p["head"]["sha"]

    def fetch(sha):  # an old head, by its full hash: GitHub serves commits that no branch holds any more, until they are collected
        if len(sha) < 40:
            try:
                sha = api(f"repos/{repo}/commits/{sha}", token)["sha"]
            except OSError:
                return
        git(cwd, "fetch", "-q", "--no-tags", "origin", sha, ok=True)
    # The pull request's commits are only read here (diff, patch-id), never run: this runs main's script on main's checkout.
    git(cwd, "fetch", "-q", "--no-tags", "origin", f"+refs/heads/{p['base']['ref']}:refs/review/base", f"+refs/pull/{pr}/head:refs/review/head")
    passed, say = verdict(cwd, "refs/review/base", head, comments, fetch)
    print("\n".join(say))
    if status is None:
        return 0 if passed else 1
    # A status is at most 140 characters: the last line, which names the clearance or what is missing.
    line = say[-1].removeprefix("review: ")
    api(f"repos/{repo}/statuses/{head}", os.environ["GITHUB_TOKEN"],
        {"state": "success" if passed else "failure", "context": "review", "description": line[:140], "target_url": status})
    print(f"review: posted {'success' if passed else 'failure'} on {head}")
    return 0


def self_test():
    bad = []

    def check(name, got, want, say):
        print(f"{'ok   ' if got == want else 'WRONG'} {name}: {'passes' if got else 'fails'}")
        if got != want:
            bad.append(name)
            print("\n".join("      " + s for s in say))

    with tempfile.TemporaryDirectory() as d:
        run = lambda *a: git(d, *a)
        run("init", "-q", "-b", "main")
        run("config", "user.email", "t@example.invalid")
        run("config", "user.name", "t")

        def commit(path, text, msg):
            p = os.path.join(d, path)
            os.makedirs(os.path.dirname(p), exist_ok=True)
            with open(p, "a") as f:
                f.write(text)
            run("add", path)
            run("commit", "-q", "-m", msg)
            return run("rev-parse", "HEAD").strip()

        commit("snowglob/crates/net/src/lib.rs", "pub fn a() {}\n", "a")
        commit("snowglob/docs/A.md", "a\n", "docs")
        base = run("rev-parse", "main").strip()
        member = lambda h, b, a="MEMBER", who="r": {"user": {"login": who}, "author_association": a, "body": f"cleared {h} against {b} by review"}

        run("checkout", "-q", "-b", "t", base)
        commit("snowglob/crates/net/tests/t.rs", "#[test] fn t() {}\n", "test only")
        commit("snowglob/crates/net/src/lib.rs", "// a comment\n", "comment only")
        commit("snowglob/sdk/x.py", "x = 1\n", "sdk")
        ok, say = verdict(d, "main", "t", [])
        check("tests, comments and sdk alone need no line", ok, True, say)

        run("checkout", "-q", "-b", "p", base)
        h1 = commit("snowglob/crates/net/src/lib.rs", "pub fn b() {}\n", "product")
        ok, say = verdict(d, "main", "p", [])
        check("product code of net with no line", ok, False, say)
        ok, say = verdict(d, "main", "p", [member(h1, base)])
        check("a member's line for this head", ok, True, say)
        ok, say = verdict(d, "main", "p", [member(h1, base, "COLLABORATOR"), {"body": "cleared nothing"}])
        check("a collaborator's line for this head", ok, True, say)
        for a in ("NONE", "CONTRIBUTOR", "FIRST_TIME_CONTRIBUTOR", "FIRST_TIMER"):
            ok, say = verdict(d, "main", "p", [member(h1, base, a, "stranger")])
            check(f"a line by a stranger ({a})", ok, False, say)
        ok, say = verdict(d, "main", "p", [{"user": {"login": "x"}, "author_association": "MEMBER", "body": f"cleared {h1} by review"}])
        check("a line without a base", ok, False, say)

        # main moves; the pull request is rebased onto it: the same net change.
        run("checkout", "-q", "main")
        commit("snowglob/crates/fs/src/lib.rs", "pub fn c() {}\n", "main moves")
        run("checkout", "-q", "-b", "p2", "main")
        run("cherry-pick", h1)
        ok, say = verdict(d, "main", "p2", [member(h1, base)])
        check("rebased onto a moved main, the old line", ok, True, say)
        # main merged into it instead.
        run("checkout", "-q", "-b", "p3", h1)
        run("merge", "-q", "--no-edit", "main")
        ok, say = verdict(d, "main", "p3", [member(h1, base)])
        check("main merged in, the old line", ok, True, say)
        # a real change after the line.
        commit("snowglob/crates/net/src/lib.rs", "pub fn d() {}\n", "more product")
        ok, say = verdict(d, "main", "p3", [member(h1, base)])
        check("a change of the code after the line", ok, False, say)
        # a test added after the line: still a new net change, so a new line.
        run("checkout", "-q", "-b", "p4", h1)
        commit("snowglob/crates/net/tests/u.rs", "#[test] fn u() {}\n", "a test")
        ok, say = verdict(d, "main", "p4", [member(h1, base)])
        check("a test added after the line changes the net change", ok, False, say)
        # an old head that isn't here and can't be fetched.
        ok, say = verdict(d, "main", "p", [member("ab" * 20, base)], fetch=lambda sha: None)
        check("an old head that can't be fetched", ok, False, say)
        check("  ... and it says so", any("can't be fetched" in s for s in say), True, say)
        ok, say = verdict(d, "main", "p", [member("ab" * 20, base), member(h1, base)], fetch=lambda sha: None)
        check("an unfetchable line and a good one", ok, True, say)

    print("review.py: ALL AS EXPECTED" if not bad else f"review.py: WRONG: {', '.join(bad)}")
    return 1 if bad else 0


if __name__ == "__main__":
    a = sys.argv[1:]
    if a == ["--self-test"]:
        sys.exit(self_test())
    if len(a) in (4, 6) and a[0] == "--repo" and a[2] == "--pr" and (len(a) == 4 or a[4] == "--status"):
        sys.exit(ci(a[1], a[3], a[5] if len(a) == 6 else None))
    sys.exit(__doc__)
