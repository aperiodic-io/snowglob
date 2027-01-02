#!/usr/bin/env python3
"""review.py: whether a pull request has the review it needs, for the CI check `review` (.github/workflows/review.yml).

What needs review: product code of the crates in REVIEWED (snowglob/crates/<crate>/...), the workspace's Cargo.toml and
Cargo.lock, and every change in CI (the workflows and the scripts of the checks). not_product() tells product code from the rest: the crate's own tests/, a .md file, a module of src/ that its parent
declares `#[cfg(test)] mod x;` (x.rs or x/mod.rs; not `#[cfg(any(test, ...))]`, not one with `#[path]`), a change whose lines are all blank or
comment (by the brace scanner in .rs, so `//` in a string is code; whole-line comments in .c and .h; in any other kind of file
none), and in src/*.rs the lines of a `#[cfg(test)] mod tests { }` block, the lines that only bind a switch (`switch("PK_X")`),
comments that name PK_, and a whole planted block that the change adds and that only fails (BODY). What can't be judged
(binary, not UTF-8, braces that can't be followed) needs review.
The pull request is judged as one diff, merge-base with main..head; each merge commit in it also by its resolution alone, against
git's own merge of its two parents.

A clearance covers the pull request's net change in the reviewed part, not a commit. A reviewer clears it with a comment on the
pull request that holds the line, on its own, of full hashes, not in a quote or a code block

    cleared <head> against <base> by review

It counts for the head it names, and for a later head when the key of merge-base(head, base)..head is the same: the patch-id
(`git patch-id --stable`) of the net diff in the files of REVIEWED outside their tests/ and .md files, and the workspace's. So a
rebase, a merge of main, a test under tests/ or a doc added later keeps it. When the key differs, only the change since needs
review: the two net diffs, of the cleared head against its base and of this head against main, are compared hunk by hunk, without
line numbers, and if they hold the same hunks the clearance counts; else the run's log shows the hunks that one has and the other
hasn't (the interdiff: what changed in src, also in a `mod tests` block, or the resolution of a conflict there), the status says
whose clearance it is since, and a reviewer who has read that writes the line for the new head. An old head that can't be fetched
is named, and a new line is needed.

Only comments by a person (user.type User; a bot or an app clears nothing) who may write to the repository count (its
permission admin, maintain or write, asked of the API for each login): anybody can comment here. A comment's author_association isn't asked: the workflow's token reads a member whose
membership is private as CONTRIBUTOR.

    review.py --repo OWNER/NAME --pr N       in CI: GITHUB_TOKEN; prints the verdict, exit 1 if review is missing
    review.py --repo OWNER/NAME --pr N --status URL
                                             the same, and posts it as the commit status `review` on the pull request's head,
                                             with URL (the run) as its link; exit 0 unless the status can't be posted
    review.py --self-test                    the rules on made-up repositories and comments, and that the workflow runs
                                             nothing of the pull request
"""
import json
from collections import Counter
import os
import re
import subprocess
import sys
import tempfile
import urllib.error
import urllib.parse
import urllib.request

REVIEWED = ("dome", "flake", "flurry", "crystal", "fs", "storage", "net", "base-edge", "base-server", "mold", "seal")
# What decides what runs and what passes: the workflows, and the scripts of the checks. Every change there needs review.
CI = (".github/workflows/", "snowglob/scripts/review.py", "snowglob/scripts/check.sh", "snowglob/scripts/release-tests.py", "snowglob/scripts/controls.py",
      "snowglob/scripts/commit-msg.py", "snowglob/scripts/snowglob-ready.py", "snowglob/scripts/risk.txt")
WRITERS = {"admin", "maintain", "write"}
# A clearance is a line of its own, of full hashes; not in a quote (a line that begins with >), a code block or an indented one.
LINE = re.compile(r"[ \t]{0,3}cleared ([0-9a-f]{40}) against ([0-9a-f]{40}) by review[ \t]*")
WORKSPACE = ("snowglob/Cargo.toml", "snowglob/Cargo.lock")
EMPTY_TREE = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
# The reviewed part, as pathspecs: the key of a clearance is the net diff in it.
KEY_PATHS = [f"snowglob/crates/{c}/" for c in REVIEWED] + list(WORKSPACE) + list(CI) + [f":(exclude)snowglob/crates/{c}/tests/" for c in REVIEWED] \
    + [":(exclude,glob)**/*.md"]

SWITCH = re.compile(r"""let\s+(?:_|[a-z_][a-z0-9_]*)\s*(?::\s*[A-Za-z]+\s*)?=\s*(?P<path>(?:\w+::)*)switch\("PK_[A-Z0-9_]+"\)"""
                    r"""(?:\.(?:is_ok|is_err|is_some|is_none)\(\))?\s*;""")
RAW = re.compile(r'b?r(?P<h>#*)"')
CHAR = re.compile(r"b?'(\\u\{[0-9a-fA-F]+\}|\\.|[^\\'\n])'")
TESTS = re.compile(r"#\[cfg\(test\)\]\s*(?:#\[[^\]\n]*\]\s*)*(?:pub(?:\([a-z]+\))?\s+)?mod\s+tests\s*\{")
READS = r'(?P<path>(?:\w+::)*)switch\("PK_[A-Z0-9_]+"\)\.(?:is_ok|is_some)\(\)'
# What a planted block may do, line by line: fail, and nothing else. Anything else in it needs review.
# A literal or a path (no call, no field): what a planted block may return.
FAULT = r'(?:-?[0-9][0-9_]*|true|false|"[^"\\]*"|[A-Za-z_]\w*(?:::\w+)*)'
BODY = re.compile(rf"""(?:panic|unreachable)!\((?:"[^"\\]*")?\);?|return Err\({FAULT}\);|return {FAULT};""")
VALUE = r'!?[A-Za-z_][\w.]*(?:\.is_[a-z_]+\(\))?'
TERM = rf'{VALUE}(?: (?:==|!=|<=|>=|<|>) (?:{VALUE}|[0-9][0-9_]*))?'
# The switch first: what follows it (&&) is never evaluated in a build without it.
PLANT_IF = re.compile(rf"\s*if {READS}(?: && {TERM})* \{{\s*$")


def switch_ok(prefix, path, text):
    """Whether `<prefix>switch(` is snowglob's switch: flake's or flurry's, named in full, or as their own crate names it, or
    bare where the file brings it in by `use`. Any other switch is somebody's code, and needs review."""
    if prefix in ("snowglob_flake::", "snowglob_flurry::mem::"):
        return True
    crate = path.split("/")[2] if path.startswith("snowglob/crates/") else ""
    if (crate, prefix) in (("flake", "crate::"), ("flurry", "mem::"), ("flurry", "crate::mem::")):
        return True
    return prefix == "" and bool(re.search(r"^\s*use (?:snowglob_flake::switch|snowglob_flurry::mem::switch);\s*$", text, re.M))


def git(cwd, *args, ok=False, raw=False):
    p = subprocess.run(["git", "-C", cwd, *args], capture_output=True)
    if p.returncode and not ok:
        raise RuntimeError(f"git {' '.join(args)}: {p.stderr.decode(errors='replace').strip()}")
    if p.returncode:
        return None
    return p.stdout if raw else p.stdout.decode(errors="replace")


# Which lines are code: braces that strings, raw strings, characters and comments don't count in.
def braces(text):
    i, n, stack, pairs, other = 0, len(text), [], {}, []
    while i < n:
        c = text[i]
        if text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
        elif text.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif text.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            if depth:
                return None
        elif (m := RAW.match(text, i)) and not (i and (text[i - 1].isalnum() or text[i - 1] == "_")):
            end = text.find('"' + m["h"], m.end())
            if end < 0:
                return None
            j = end + 1 + len(m["h"])
        elif c == '"' or text.startswith('b"', i):
            j = i + (2 if c == "b" else 1)
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            if j >= n:
                return None
            j += 1
        elif (c == "'" or text.startswith("b'", i)) and (m := CHAR.match(text, i)):
            j = m.end()
        else:
            if c == "{":
                stack.append(i)
            elif c == "}":
                if not stack:
                    return None
                pairs[stack.pop()] = i
            i += 1
            continue
        other.append((i, j, "comment" if text.startswith("/", i) else "text"))
        i = j
    return None if stack else (pairs, other)


def test_spans(text):
    """The lines (first, last) of each `#[cfg(test)] mod tests { }`; none if the braces can't be followed."""
    b = braces(text)
    if b is None:
        return []
    pairs, other = b
    spans = []
    for m in TESTS.finditer(text):
        if any(a <= m.start() < z for a, z, _ in other) or m.end() - 1 not in pairs:
            continue
        spans.append((text.count("\n", 0, m.start()) + 1, text.count("\n", 0, pairs[m.end() - 1]) + 1))
    return spans


def plant_blocks(text, added, path):
    """The lines (first, last) of each planted block that the change adds whole: `if ...switch("PK_X").is_ok() {` to its `}`."""
    b = braces(text)
    if b is None:
        return []
    pairs, _ = b
    lines, starts, at = text.split("\n"), [], 0
    for line in lines:
        starts.append(at)
        at += len(line) + 1
    out = []
    for n in sorted(added):
        m = PLANT_IF.fullmatch(lines[n - 1]) if n <= len(lines) else None
        if not m or not switch_ok(m["path"], path, text):
            continue
        close = pairs.get(starts[n - 1] + lines[n - 1].rindex("{"))
        if close is None:
            continue
        end = text.count("\n", 0, close) + 1
        if lines[end - 1].strip() != "}" or not all(k in added for k in range(n, end + 1)):
            continue
        quiet = comment_lines(text)
        if not all(k in quiet or BODY.fullmatch(lines[k - 1].strip()) for k in range(n + 1, end - 1 + 1)):
            continue
        top = n
        while top - 1 in added and top - 1 in quiet:
            top -= 1
        out.append((top, end))
    return out


def comment_lines(text):
    """The numbers of the lines that are blank or all comment, by the brace scanner: `//` in a string is no comment."""
    b = braces(text)
    if b is None:
        return set()
    marks = [(a, z) for a, z, kind in b[1] if kind == "comment"]
    out, at = set(), 0
    for n, line in enumerate(text.split("\n"), 1):
        if all(c.isspace() or any(a <= at + i < z for a, z in marks) for i, c in enumerate(line)):
            out.add(n)
        at += len(line) + 1
    return out


def remarks(path, text, part):
    """Whether the changed lines of `part` are all blank or comment in `text`; only for kinds of files that we can read."""
    if path.endswith(".rs"):
        quiet = comment_lines(text)
        return all(n in quiet for n, _ in part)
    if path.endswith((".c", ".h")):
        return all(re.fullmatch(r"\s*(?://.*|/\*.*?\*/)?\s*", line) for _, line in part)
    return False


def plant(line, n, quiet, path, text):
    s = line.strip()
    m = SWITCH.fullmatch(s)
    return bool(m and switch_ok(m["path"], path, text)) or (n in quiet and "PK_" in s)


def blob(cwd, rev, path):
    """The file at rev: "" if it isn't there, None if it isn't UTF-8."""
    b = git(cwd, "cat-file", "blob", f"{rev}:{path}", ok=True, raw=True)
    if b is None:
        return ""
    try:
        return b.decode()
    except UnicodeDecodeError:
        return None


def changed_lines(cwd, old, new, path):
    """(taken out, put in), each [(line number, text)]; None for a binary change."""
    d = git(cwd, "diff", "-U0", "--no-renames", "--no-ext-diff", "--no-textconv", old, new, "--", path)
    if re.search(r"^Binary files ", d, re.M) or "GIT binary patch" in d:
        return None
    gone, came, a, b = [], [], 0, 0
    for line in d.splitlines():
        if m := re.match(r"@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@", line):
            a, b = int(m[1]), int(m[2])
        elif line.startswith(("---", "+++")) and not a and not b:
            continue
        elif line.startswith("-"):
            gone.append((a, line[1:]))
            a += 1
        elif line.startswith("+"):
            came.append((b, line[1:]))
            b += 1
    return gone, came


def crate_of(path):
    if path in WORKSPACE:
        return "the workspace"
    if path in CI or path.startswith(CI[0]):
        return "CI"
    p = path.split("/")
    return p[2] if len(p) >= 4 and p[:2] == ["snowglob", "crates"] and p[2] in REVIEWED else None


def test_module(cwd, rev, path):
    """Whether the file at `path` is a module that its parent declares `#[cfg(test)] mod x;` at rev: x.rs or x/mod.rs in the
    crate's src/, compiled only for its tests. `#[cfg(any(test, ...))]`, a `#[path]` or a declaration inside a block don't count."""
    p = path.split("/")
    if len(p) < 5 or p[:2] != ["snowglob", "crates"] or p[3] != "src" or not path.endswith(".rs"):
        return False
    name, d = (p[-2], p[:-2]) if p[-1] == "mod.rs" else (p[-1][:-3], p[:-1])
    if name in ("lib", "main", "mod") or len(d) < 4:
        return False
    # Who may declare it: d/mod.rs, d.rs, or for the top of src/ lib.rs and main.rs.
    heads = ["/".join(d + ["mod.rs"])]
    heads += ["/".join(d + ["lib.rs"]), "/".join(d + ["main.rs"])] if len(d) == 4 else ["/".join(d[:-1] + [d[-1] + ".rs"])]
    decl = re.compile(rf"(?:pub(?:\([a-z]+\))? )?mod {re.escape(name)};\s*")
    for h in heads:
        lines = (blob(cwd, rev, h) or "").split("\n")
        for i, line in enumerate(lines):
            if not decl.fullmatch(line):
                continue
            attrs = []
            for above in reversed(lines[:i]):
                if not above.startswith("#["):
                    break
                attrs.append(above.strip())
            if "#[cfg(test)]" in attrs and not any(a.startswith("#[path") for a in attrs):
                return True
    return False


def test_decls(text, part):
    """The spans of `#[cfg(test)] mod x;` (with other attributes, not #[path]) that the change takes out or puts in whole: their
    lines bring no code. One of whose lines stays is reviewed, so that taking the #[cfg(test)] away is."""
    changed, lines, out = {n for n, _ in part}, text.split("\n"), []
    for i, line in enumerate(lines):
        if not re.fullmatch(r"\s*(?:pub(?:\([a-z]+\))? )?mod [a-z_][a-z0-9_]*;\s*", line):
            continue
        j = i
        while j > 0 and lines[j - 1].strip().startswith("#["):
            j -= 1
        attrs = [x.strip() for x in lines[j:i]]
        if "#[cfg(test)]" in attrs and not any(a.startswith("#[path") for a in attrs) and all(n in changed for n in range(j + 1, i + 2)):
            out.append((j + 1, i + 1))
    return out


def not_product(cwd, path, old, new):
    p = path.split("/")
    if len(p) < 4 or p[:2] != ["snowglob", "crates"]:
        return False
    if p[3] == "tests" and len(p) > 4 or path.endswith(".md"):
        return True
    if all(test_module(cwd, r, path) for r in (old, new) if blob(cwd, r, path) != ""):
        return True
    before, after = blob(cwd, old, path), blob(cwd, new, path)
    lines = changed_lines(cwd, old, new, path)
    if before is None or after is None or lines is None:
        return False
    if remarks(path, before, lines[0]) and remarks(path, after, lines[1]):
        return True
    if p[3] != "src" or not path.endswith(".rs"):
        return False
    for text, part, blocks in ((before, lines[0], []), (after, lines[1], plant_blocks(after, {n for n, _ in lines[1]}, path))):
        spans, quiet = test_spans(text) + blocks + test_decls(text, part), comment_lines(text)
        for n, line in part:
            if not (any(a <= n <= z for a, z in spans) or plant(line, n, quiet, path, text)):
                return False
    return True


def basis(cwd, c):
    """What a commit is judged against: its parent; for a merge, git's own merge of its two parents, so that only its
    resolution counts; for a root, the empty tree."""
    ps = git(cwd, "rev-list", "--parents", "-n1", c).split()[1:]
    if not ps:
        return EMPTY_TREE
    if len(ps) == 2:
        r = subprocess.run(["git", "-C", cwd, "merge-tree", "--write-tree", ps[0], ps[1]], capture_output=True, text=True)
        if r.returncode in (0, 1) and r.stdout.split():
            return r.stdout.split()[0]
    return ps[0]


def review_files(cwd, old, new):
    files = git(cwd, "diff", "--name-only", "--no-renames", "-z", old, new).split("\0")
    return sorted(f for f in files if f and crate_of(f) and not not_product(cwd, f, old, new))


def what_needs(cwd, base, head):
    """[(what, files)] that need review: the net change base..head, and the resolution of each merge commit in it."""
    need = []
    files = review_files(cwd, base, head)
    if files:
        need.append(("the net change", files))
    for c in git(cwd, "rev-list", "--merges", f"{base}..{head}").split():
        files = review_files(cwd, basis(cwd, c), c)
        if files:
            need.append((f"the resolution of merge {c[:12]}", files))
    return need


def reviewed_diff(cwd, a, b):
    """The net diff a..b in the reviewed part: KEY_PATHS, without the modules that are compiled for tests alone."""
    files = git(cwd, "diff", "--name-only", "--no-renames", "-z", a, b, "--", *KEY_PATHS).split("\0")
    keep = [f for f in files if f and not any(test_module(cwd, r, f) for r in (a, b) if blob(cwd, r, f) != "")]
    if not keep:
        return ""
    return git(cwd, "diff", "--no-color", "--no-ext-diff", "--no-textconv", "--no-renames", f"{a}..{b}", "--", *keep)


def hunks(diff):
    """The hunks of a diff, each (file, its lines without the line numbers): what a rebase alone doesn't change."""
    out, f, h = [], None, None
    for line in diff.splitlines():
        if line.startswith("diff --git "):
            f, h = line, None
        elif line.startswith("@@"):
            h = [re.sub(r"^@@ -\d+(?:,\d+)? \+\d+(?:,\d+)? @@.*", "@@", line)]
            out.append((f, h))
        elif h is not None:
            h.append(line)
        elif not line.startswith("index "):
            out.append((f, [line]))  # what a file without hunks says: a mode, a new or a binary file
    return [(f, tuple(h)) for f, h in out]


def interdiff(cwd, old, new):
    """What changed in the reviewed code between two net diffs, each (a, b): the hunks of one that the other hasn't, [] if none."""
    was, now = Counter(hunks(reviewed_diff(cwd, *old))), Counter(hunks(reviewed_diff(cwd, *new)))
    out = []
    for word, part in (("no longer there", was - now), ("new", now - was)):
        for (f, h), n in sorted(part.items()):
            out += [f"{word}: {f.removeprefix('diff --git ')}"] + ["  " + x for x in h]
    return out


def key(cwd, a, b):
    """The patch-id of the net diff a..b in the reviewed part; None if it changes nothing there."""
    diff = reviewed_diff(cwd, a, b)
    if not diff:
        return None
    p = subprocess.run(["git", "-C", cwd, "patch-id", "--stable"], input=diff, capture_output=True, text=True, check=True)
    return p.stdout.split()[0] if p.stdout.strip() else None


def lines_of(body):
    """The (head, base) of each clearance line of a comment: a line of its own, outside fenced code."""
    out, fence = [], None
    # What an HTML comment holds isn't shown, so it says nothing: taken out first, also one that isn't closed.
    body = re.sub(r"<!--.*?(?:-->|\Z)", "", body.replace("\r", ""), flags=re.S)
    # Nor what a <script> or <style> holds: GitHub drops both when it shows a comment.
    body = re.sub(r"<(script|style)\b[^>]*>.*?(?:</\1\s*>|\Z)", "", body, flags=re.S | re.I)
    for line in body.split("\n"):
        if m := re.match(r"\s{0,3}(`{3,}|~{3,})", line):
            if fence is None:
                fence = m.group(1)[0] * len(m.group(1))
            elif m.group(1).startswith(fence):
                fence = None
            continue
        if fence is None and (m := LINE.fullmatch(line)):
            out.append((m.group(1), m.group(2)))
    return out


def writers(ask):
    """Whether a login may write to the repository, from ask(login): the API's answer to
    repos/{repo}/collaborators/{login}/permission, or None where it has none (404). Asked once for each login."""
    known = {}

    def may(login):
        if login not in known:
            a = ask(login) or {}
            known[login] = a.get("role_name") in WRITERS or a.get("permission") in ("admin", "write")
        return known[login]
    return may


def clearances(comments, may):
    """(head, base, who) of each line in a comment of a writer (may); and what was left out, and why."""
    found, ignored = [], []
    for c in comments:
        user = c.get("user") or {}
        who = user.get("login")
        lines = lines_of(c.get("body") or "")
        if not lines:
            continue
        if user.get("type") != "User":  # a bot or an app: whatever it may write, it clears nothing, and isn't asked
            ignored.append(f"a line by {who or '?'} ({user.get('type')}): only a person clears")
            continue
        if not who or not may(who):
            ignored.append(f"a line by {who or '?'}: only who may write to the repository (admin, maintain, write) clears")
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


def verdict(cwd, main, head, comments, may, fetch=None):
    """(passed, lines to print)."""
    head = git(cwd, "rev-parse", head).strip()
    base = git(cwd, "merge-base", main, head).strip()
    need = what_needs(cwd, base, head)
    if not need:
        return True, ["review: nothing in this pull request needs review"]
    say = ["review: these need review:"] + [f"  {w}: {', '.join(f)}" for w, f in need]
    want = key(cwd, base, head)
    found, ignored = clearances(comments, may)
    say += [f"  ignored: {i}" for i in ignored]
    since = None
    for h, b, who in found:
        hf, bf = resolve(cwd, h, fetch), resolve(cwd, b, fetch)
        if not hf or not bf:
            say.append(f"  {h} against {b} by {who}: {'the head' if not hf else 'the base'} can't be fetched; a new line is needed")
            continue
        if hf == head:
            return True, say + [f"review: cleared by {who}, {h[:12]} against {b[:12]}: this head"]
        mb = git(cwd, "merge-base", hf, bf, ok=True)
        if not mb:
            say.append(f"  {h[:12]} against {b[:12]} by {who}: the two have no common commit; a new line is needed")
            continue
        if want and key(cwd, mb.strip(), hf) == want:
            return True, say + [f"review: cleared by {who}, {h[:12]} against {b[:12]}: the same change of the reviewed code"]
        d = interdiff(cwd, (mb.strip(), hf), (base, head))
        if not d:
            return True, say + [f"review: cleared by {who}, {h[:12]} against {b[:12]}: the same change of the reviewed code, moved"]
        say.append(f"  {h[:12]} against {b[:12]} by {who}: the reviewed code has changed since, by {len(d)} lines")
        if since is None or len(d) < len(since[1]):
            since = (h, d)
    if since:
        h, d = since
        say += [f"review: the change of the reviewed code since {h[:12]} was cleared (the two net diffs compared):"]
        say += ["    " + line for line in d]
        return False, say + [f"review: MISSING: needs review of the change since {h[:12]} alone, shown in this run's log, then a line for head {head[:12]}"]
    return False, say + [f"review: MISSING: needs a reviewer's clearance comment for head {head[:12]} (see CONTRIBUTING.md)"]


def api(path, token, data=None):
    req = urllib.request.Request(f"https://api.github.com/{path}", data=None if data is None else json.dumps(data).encode(),
                                 headers={"Accept": "application/vnd.github+json", "Authorization": f"Bearer {token}"})
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


def refspecs(p, pr):
    """What is fetched to judge pull request `pr`, as the API describes it in `p`: main and its head. Main whatever base the
    pull request names: the base can be changed after the status is posted, and the status stays on the head."""
    return "+refs/heads/main:refs/review/base", f"+refs/pull/{pr}/head:refs/review/head"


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
        git(cwd, "fetch", "-q", "--no-tags", "origin", sha, ok=True)
    # The pull request's commits are only read here (diff, patch-id), never run: this runs main's script on main's checkout.
    git(cwd, "fetch", "-q", "--no-tags", "origin", *refspecs(p, pr))
    def ask(login):
        try:
            return api(f"repos/{repo}/collaborators/{urllib.parse.quote(login, safe='')}/permission", token)
        except urllib.error.HTTPError as e:
            if e.code == 404:  # not a user here; any other answer stops the check, and no status is posted
                return None
            raise
    passed, say = verdict(cwd, "refs/review/base", head, comments, writers(ask), fetch)
    # What is printed holds the pull request's own lines (the change since a clearance): no line of it may be a workflow command.
    stop = os.urandom(16).hex()
    print(f"::stop-commands::{stop}\n" + "\n".join(say) + f"\n::{stop}::")
    if status is None:
        return 0 if passed else 1
    # A status is at most 140 characters: the last line, which names the clearance or what is missing.
    line = say[-1].removeprefix("review: ")
    api(f"repos/{repo}/statuses/{head}", token,
        {"state": "success" if passed else "failure", "context": "review", "description": line[:140], "target_url": status})
    print(f"review: posted {'success' if passed else 'failure'} on {head}")
    return 0


def workflow_problems(text):
    """What in review.yml could run the pull request's code or write more than a status: it must check out only main, and run
    only main's script."""
    bad = []
    if re.search(r"^\s*pull_request\s*:", text, re.M):
        bad.append("it runs on pull_request, with the pull request's workflow and script")
    for m in re.finditer(r"uses:\s*actions/checkout@[^\n]*\n((?:\s+with:[^\n]*\n?)?)", text):
        if re.search(r"\b(ref|repository)\s*:", m.group(1)):
            bad.append(f"a checkout of something else than main: {m.group(1).strip()}")
    perms = re.search(r"^permissions:\s*(\{[^}]*\})", text, re.M)
    if not perms or set(re.findall(r"([a-z-]+)\s*:\s*write", perms.group(1))) != {"statuses"} or "write-all" in text:
        bad.append(f"its permissions are not read and statuses: write alone: {perms.group(1) if perms else 'none'}")
    lines = text.split("\n")
    for i, line in enumerate(lines):
        m = re.match(r"(\s*)(?:-\s*)?run:\s*(.*)$", line)
        if not m:
            continue
        cmds = [m.group(2)]
        if m.group(2).strip() in ("|", ">", "|-", ">-"):
            cmds = []
            for nxt in lines[i + 1:]:
                if nxt.strip() and len(nxt) - len(nxt.lstrip()) <= len(m.group(1)):
                    break
                cmds.append(nxt)
        for r in (c.strip() for c in cmds):
            if r and not re.fullmatch(r"python3 -I snowglob/scripts/review\.py [-\w \"$]*", r):
                bad.append(f"a step runs something else than main's review.py: {r}")
    if not re.search(r"types: \[created, edited, deleted\]", text):
        bad.append("a comment that is deleted doesn't run it again")
    gate = """contains(fromJSON('["OWNER", "MEMBER", "COLLABORATOR"]'), github.event.comment.author_association)"""
    if text.count(gate) != 2:
        bad.append("a stranger's comment runs it, or cancels a run, as well as a reviewer's")
    if re.search(r"refs/pull|head\.(sha|ref)|FETCH_HEAD|git (checkout|switch|worktree)", text):
        bad.append("it names the pull request's head where only the script may")
    return bad


def self_test():
    bad = []

    def check(name, got, want, say=()):
        print(f"{'ok   ' if got == want else 'WRONG'} {name}: {got}")
        if got != want:
            bad.append(name)
            print("\n".join("      " + s for s in say))

    check("a pull request into another branch is judged against main", refspecs({"base": {"ref": "x"}}, "7")[0], "+refs/heads/main:refs/review/base")

    # The workflow, as it is here, and planted faults in it.
    wf = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../.github/workflows/review.yml")
    if os.path.exists(wf):
        text = open(wf).read()
        check("review.yml runs nothing of the pull request", workflow_problems(text), [])
        for name, planted in [
            ("a checkout of the head", text.replace("persist-credentials: false,", "ref: ${{ github.event.pull_request.head.sha }}, persist-credentials: false,")),
            ("pull_request", text.replace("  pull_request_target:", "  pull_request:\n  pull_request_target:")),
            ("contents: write", text.replace("contents: read", "contents: write")),
            ("a step that runs the head's script", text.replace("--self-test\n", "--self-test\n      - run: git checkout FETCH_HEAD && sh x.sh\n", 1)),
            ("no run for a deleted comment", text.replace("created, edited, deleted", "created, edited")),
            ("no gate for strangers", text.replace("github.event.issue.pull_request\n      && contains", "github.event.issue.pull_request\n      || contains")
             .replace("contains(fromJSON('[\"OWNER\", \"MEMBER\", \"COLLABORATOR\"]'), github.event.comment.author_association))\n", "true)\n", 1)),
        ]:
            check(f"  ... planted: {name}, is found", bool(workflow_problems(planted)), True)
    else:
        print("NOT RUN: review.yml: not in this tree")

    # The API's answers, made up: what repos/{repo}/collaborators/{login}/permission says of each login; None is a 404.
    answers = {"r": {"permission": "write", "role_name": "write"}, "x": {"permission": "write", "role_name": "write"},
               "an-admin": {"permission": "admin", "role_name": "admin"},
               "a-maintainer": {"permission": "write", "role_name": "maintain"},
               "a-writer": {"permission": "write", "role_name": "write"},
               "a-triager": {"permission": "read", "role_name": "triage"},
               "a-reader": {"permission": "read", "role_name": "read"},
               "nobody": {"permission": "none", "role_name": "none"}}
    asked = []

    def ask(login):
        asked.append(login)
        return answers.get(login)
    V = lambda *a, **k: verdict(*a, writers(ask), **k)

    with tempfile.TemporaryDirectory() as d:
        run = lambda *a: git(d, *a)
        run("init", "-q", "-b", "main")
        run("config", "user.email", "t@example.invalid")
        run("config", "user.name", "t")

        def write(path, text, msg, mode="a"):
            p = os.path.join(d, path)
            os.makedirs(os.path.dirname(p), exist_ok=True)
            with open(p, mode) as f:
                f.write(text)
            run("add", path)
            run("commit", "-q", "-m", msg)
            return run("rev-parse", "HEAD").strip()

        lib = "snowglob/crates/net/src/lib.rs"
        write(lib, "use snowglob_flake::switch;\n\npub fn a() {\n    work();\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() { let s = \"}\"; }\n}\n", "a", "w")
        write("snowglob/crates/net/src/other.rs", "pub fn o() {\n    work();\n}\n", "other")
        write("snowglob/crates/flake/src/lib.rs", "pub fn f() {\n    work();\n}\n", "flake")
        write("snowglob/docs/A.md", "a\n", "docs")
        write("snowglob/crates/dome/src/lib.rs", "#[cfg(test)]\nmod testwait;\nmod waits;\n", "dome")
        write("snowglob/crates/dome/src/side.rs", "#[cfg(test)]\n#[allow(dead_code)]\npub(crate) mod waits;\nmod plain;\n"
              "#[cfg(any(test, feature = \"x\"))]\nmod either;\n#[cfg(test)]\n#[path = \"elsewhere.rs\"]\nmod moved;\n", "side")
        long = "".join(f"pub fn l{i}() {{\n    work();\n}}\n" for i in range(40))
        write("snowglob/crates/storage/src/lib.rs", long, "storage")
        for c in ("base-edge", "base-server", "mold", "seal"):
            write(f"snowglob/crates/{c}/src/lib.rs", "pub fn f() {\n    work();\n}\n", c)
        base = run("rev-parse", "main").strip()
        by = lambda h, b, a="MEMBER", who="r": {"user": {"login": who, "type": "User"}, "author_association": a, "body": f"Looked at it.\n\ncleared {h} against {b} by review\n"}

        def case(name, branch, edits, want, comments=(), fetch=None):
            run("checkout", "-q", "-B", branch, base)
            for path, text, mode in edits:
                write(path, text, name, mode)
            ok, say = V(d, "main", branch, list(comments), fetch)
            check(name, ok, want, say)
            return run("rev-parse", "HEAD").strip()

        original = open(os.path.join(d, lib)).read()
        case("a test under tests/", "t1", [("snowglob/crates/net/tests/t.rs", "#[test] fn u() {}\n", "a")], True)
        case("a comment", "t2", [(lib, "// why a() is so\n", "a")], True)
        case("a test in mod tests", "t3", [(lib, original.replace("fn t() {", "fn t() { let x = 1;"), "w")], True)
        case("a crate that isn't reviewed", "t4", [("snowglob/crates/glint/src/lib.rs", "pub fn g() {}\n", "a")], True)
        at = "pub fn a() {\n"
        case("a planted block", "t5", [(lib, original.replace(at, at + "    // the control: a() fails\n"
                                                                "    if switch(\"PK_A_FAILS\").is_ok() {\n        panic!();\n    }\n"), "w")], True)
        case("a switch bound alone", "t6", [(lib, original.replace(at, at + "    let _ = switch(\"PK_A\");\n"), "w")], True)
        case("a switch read inside other code", "t7", [(lib, original.replace(at, at + "    if switch(\"PK_A\").is_ok() || ready() { work(); }\n"), "w")], False)
        case("a planted block that reads the environment", "t11", [(lib, original.replace(at, at + "    if std::env::var(\"PK_A\").is_ok() {\n        panic!();\n    }\n"), "w")], False)
        case("a planted block that does more than fail", "t12", [(lib, original.replace(at, at + "    if switch(\"PK_A\").is_ok() {\n        open_the_door();\n    }\n"), "w")], False)
        case("a planted block that returns a fault", "t13", [(lib, original.replace(at, at + "    if snowglob_flake::switch(\"PK_A\").is_ok() {\n        return Err(Errno::EIO);\n    }\n"), "w")], True)
        case("a binding of the environment", "t14", [(lib, original.replace(at, at + "    let _ = env::var(\"PK_A\");\n"), "w")], False)
        case("// in a string is no comment", "t15", [(lib, original.replace(at, at + "    let s = \"// x\";\n"), "w")], False)
        case("// in a raw string over lines", "t16", [(lib, original.replace(at, at + "    let s = r#\"\n// PK_A\n\"#;\n"), "w")], False)
        case("a comment in a .c file of a crate", "t17", [("snowglob/crates/net/src/x.c", "/* a note */\n// more\n", "a")], True)
        case("a comment in a .toml file of a crate", "t18", [("snowglob/crates/net/Cargo.toml", "# a note\n", "a")], False)
        case("tests below src", "t19", [("snowglob/crates/net/src/tests/x.rs", "pub fn x() {}\n", "a")], False)
        case("the workspace's Cargo.lock", "t20", [("snowglob/Cargo.lock", "# changed\n", "a")], False)
        other = "snowglob/crates/net/src/other.rs"
        o_at = "pub fn o() {\n"
        o_text = "pub fn o() {\n    work();\n}\n"
        plantin = lambda cond, body="        panic!();\n": original.replace(at, at + f"    if {cond} {{\n{body}    }}\n")
        case("a switch of another crate", "t21", [(lib, plantin('evil::switch("PK_A").is_ok()'), "w")], False)
        case("a switch of another module", "t22", [(lib, plantin('mem::switch("PK_A").is_ok()'), "w")], False)
        case("flurry's switch by its full name", "t23", [(lib, plantin('snowglob_flurry::mem::switch("PK_A").is_ok()'), "w")], True)
        case("a bare switch where no use brings it in", "t24", [(other, o_text.replace(o_at, o_at + "    if switch(\"PK_A\").is_ok() {\n        panic!();\n    }\n"), "w")], False)
        case("a bare binding where no use brings it in", "t25", [(other, o_text.replace(o_at, o_at + "    let _ = switch(\"PK_A\");\n"), "w")], False)
        f_text = "pub fn f() {\n    work();\n}\n"
        f_plant = "pub fn f() {\n    if crate::switch(\"PK_A\").is_ok() {\n        panic!();\n    }\n    work();\n}\n"
        case("crate::switch in flake", "t26", [("snowglob/crates/flake/src/lib.rs", f_plant, "w")], True)
        case("crate::switch elsewhere", "t34", [(other, f_plant.replace("pub fn f", "pub fn o"), "w")], False)
        case("a planted block that sets a field", "t27", [(lib, plantin('switch("PK_A").is_ok()', "        self.open = true;\n"), "w")], False)
        case("a planted block that sets a variable", "t28", [(lib, plantin('switch("PK_A").is_ok()', "        n = 0;\n"), "w")], False)
        case("a planted block that panics with an argument", "t29", [(lib, plantin('switch("PK_A").is_ok()', "        panic!(\"{}\", open());\n"), "w")], False)
        case("a planted block that returns a value", "t30", [(lib, plantin('switch("PK_A").is_ok()', "        return libc::EIO;\n"), "w")], True)
        case("a planted block that returns a call", "t31", [(lib, plantin('switch("PK_A").is_ok()', "        return open();\n"), "w")], False)
        case("a term before the switch", "t32", [(lib, plantin('ready() && switch("PK_A").is_ok()'), "w")], False)
        case("a term after the switch", "t33", [(lib, plantin('switch("PK_A").is_ok() && n > 3'), "w")], True)
        case("a planted block with an else", "t10", [(lib, original.replace(at, at + "    if switch(\"PK_A\").is_ok() {\n        panic!();\n    } else {\n        work();\n    }\n"), "w")], False)
        case("braces that can't be followed", "t8", [(lib, original.replace("fn t() {", "fn t() { let s = r#\"; "), "w")], False)
        case("a binary file in a crate", "t9", [("snowglob/crates/net/src/x.bin", "\0\1\2", "w")], False)
        dome = "snowglob/crates/dome/src/"
        case("a module that lib.rs declares #[cfg(test)]", "t35", [(dome + "testwait.rs", "pub fn wait() {}\n", "w")], True)
        case("... the same as testwait/mod.rs", "t36", [(dome + "testwait/mod.rs", "pub fn wait() {}\n", "w")], True)
        case("a module that lib.rs declares without it", "t37", [(dome + "waits.rs", "pub fn wait() {}\n", "w")], False)
        case("a module that side.rs declares #[cfg(test)], below another attribute", "t38", [(dome + "side/waits.rs", "pub fn w() {}\n", "w")], True)
        case("a module that side.rs declares plainly", "t39", [(dome + "side/plain.rs", "pub fn w() {}\n", "w")], False)
        case("a module declared #[cfg(any(test, ...))]", "t40", [(dome + "side/either.rs", "pub fn w() {}\n", "w")], False)
        case("a #[cfg(test)] module that has a #[path]", "t41", [(dome + "side/moved.rs", "pub fn w() {}\n", "w")], False)
        case("... nor the file that the #[path] names", "t42", [(dome + "side/elsewhere.rs", "pub fn w() {}\n", "w")], False)
        case("a file of that name in another crate", "t43", [("snowglob/crates/fs/src/testwait.rs", "pub fn wait() {}\n", "w")], False)
        case("a #[cfg(test)] module declared, with its file", "t45",
             [(dome + "lib.rs", "#[cfg(test)]\nmod testwait;\nmod waits;\n#[cfg(test)]\nmod more;\n", "w"), (dome + "more.rs", "fn m() {}\n", "w")], True)
        case("... and a plain one", "t46", [(dome + "lib.rs", "#[cfg(test)]\nmod testwait;\nmod waits;\nmod more;\n", "w")], False)
        case("the #[cfg(test)] of a declaration taken away", "t47", [(dome + "lib.rs", "mod testwait;\nmod waits;\n", "w")], False)
        case("... or made #[cfg(any(test, ...))]", "t48",
             [(dome + "lib.rs", "#[cfg(any(test, feature = \"x\"))]\nmod testwait;\nmod waits;\n", "w")], False)
        case("a #[cfg(test)] declaration taken away whole", "t49", [(dome + "lib.rs", "mod waits;\n", "w")], True)
        for c in ("base-edge", "base-server", "mold", "seal"):
            case(f"product code of {c}", f"w-{c}", [(f"snowglob/crates/{c}/src/lib.rs", "pub fn g() {}\n", "w")], False)
            case("... its tests/", f"wt-{c}", [(f"snowglob/crates/{c}/tests/t.rs", "fn t() {}\n", "w")], True)
            case("... a planted switch there", f"wp-{c}", [(f"snowglob/crates/{c}/src/lib.rs", "pub fn f() {\n    if snowglob_flake::switch(\"PK_A\").is_ok() {\n"
                 "        panic!();\n    }\n    work();\n}\n", "w")], True)
        for c in ("glint", "base-sched"):
            case(f"product code of {c}, not reviewed", f"n-{c}", [(f"snowglob/crates/{c}/src/lib.rs", "pub fn g() {}\n", "w")], True)
        for f in CI:
            f = f + "x.yml" if f.endswith("/") else f
            case(f"CI: {f}", "c-" + f.replace("/", "-"), [(f, "x\n", "w")], False)
        case("CI: a comment in a workflow", "c-comment", [(".github/workflows/w.yml", "# x\n", "w")], False)
        case("another script, not reviewed", "c-other", [("snowglob/scripts/noise.py", "x\n", "w")], True)
        case("another place in .github", "c-gh", [(".github/dependabot.yml", "x\n", "w")], True)
        case("the declaration taken away with the module changed", "t44",
             [(dome + "testwait.rs", "pub fn wait() {}\n", "w"), (dome + "lib.rs", "mod testwait;\nmod waits;\n", "w")], False)

        h1 = case("product code of net, no line", "p", [(lib, "pub fn b() {}\n", "a")], False)
        for who, want in [("an-admin", True), ("a-maintainer", True), ("a-writer", True), ("a-triager", False),
                          ("a-reader", False), ("nobody", False), ("a-stranger-the-api-doesnt-know", False)]:
            ok, say = V(d, "main", "p", [by(h1, base, "NONE", who)])
            check(f"a line by {who}", ok, want, say)
        # The association is not asked: a member whose membership is private reads as CONTRIBUTOR to the workflow's token.
        ok, say = V(d, "main", "p", [by(h1, base, "CONTRIBUTOR", "a-writer")])
        check("a line by a writer the comment calls CONTRIBUTOR", ok, True, say)
        ok, say = V(d, "main", "p", [by(h1, base, "MEMBER", "a-reader")])
        check("a line by a reader the comment calls MEMBER", ok, False, say)
        ok, say = V(d, "main", "p", [{"user": None, "author_association": "OWNER", "body": f"cleared {h1} against {base} by review"}])
        check("a line by no user", ok, False, say)
        asked.clear()
        for kind in ("Bot", "Organization", None):
            ok, say = V(d, "main", "p", [{"user": {"login": "a-writer", "type": kind}, "body": f"cleared {h1} against {base} by review"}])
            check(f"a line by a writer of type {kind}", (ok, asked), (False, []), say)
        ok, say = verdict(d, "main", "p", [by(h1, base, "NONE", "a-reader"), by(h1, base, "NONE", "a-reader"),
                                           {"user": {"login": "a-writer", "type": "User"}, "body": "no line, so not asked"}, by(h1, base, "NONE", "a-writer")], writers(ask))
        check("each login is asked once, and only with a line", (ok, asked), (True, ["a-reader", "a-writer"]), say)
        try:
            verdict(d, "main", "p", [by(h1, base, "MEMBER", "a-writer")], writers(lambda login: 1 / 0))
            check("an API that fails stops the check", "a verdict", "an error")
        except ZeroDivisionError:
            check("an API that fails stops the check", "an error", "an error")
        ok, say = V(d, "main", "p", [{"user": {"login": "x", "type": "User"}, "author_association": "MEMBER", "body": f"cleared {h1} by review"}])
        check("a line without a base", ok, False, say)
        for name, body in [
            ("a line in a quote", f"> cleared {h1} against {base} by review"),
            ("a line in a code block", f"```\ncleared {h1} against {base} by review\n```"),
            ("a line in an indented code block", f"    cleared {h1} against {base} by review"),
            ("a line inside a sentence", f"Not yet: cleared {h1} against {base} by review, after the fix"),
            ("a line of short hashes", f"cleared {h1[:12]} against {base[:12]} by review"),
            ("a line in an HTML comment", f"<!-- cleared {h1} against {base} by review -->"),
            ("a line in an HTML comment over lines", f"<!--\ncleared {h1} against {base} by review\n-->"),
            ("a line after an HTML comment that isn't closed", f"<!-- later\n\ncleared {h1} against {base} by review\n"),
            ("a line in a script block", f"<script>\ncleared {h1} against {base} by review\n</script>"),
            ("a line in a style block", f"<STYLE type=\"text/css\">\ncleared {h1} against {base} by review\n</style >"),
        ]:
            ok, say = V(d, "main", "p", [{"user": {"login": "r", "type": "User"}, "author_association": "MEMBER", "body": body}])
            check(name, ok, False, say)
        check("what is missing can't be pasted as a line", any(re.search(r"cleared [0-9a-f]+ against", s) for s in say), False, say)

        # main moves; the pull request is rebased onto it, or main is merged into it: the same change of the reviewed code.
        run("checkout", "-q", "main")
        write("snowglob/crates/fs/src/lib.rs", "pub fn c() {}\n", "main moves")
        run("checkout", "-q", "-B", "p2", "main")
        run("cherry-pick", h1)
        ok, say = V(d, "main", "p2", [by(h1, base)])
        check("rebased onto a moved main, the old line", ok, True, say)
        run("checkout", "-q", "-B", "p3", h1)
        run("merge", "-q", "--no-edit", "main")
        ok, say = V(d, "main", "p3", [by(h1, base)])
        check("main merged in, the old line", ok, True, say)
        merged = run("rev-parse", "HEAD").strip()
        ok, say = V(d, "main", "p3", [])
        check("main merged in needs no more than the change itself", any("resolution" in s for s in say), False, say)
        write("snowglob/crates/net/tests/v.rs", "#[test] fn v() {}\n", "a test after the line")
        write("snowglob/crates/net/README.md", "more\n", "a doc after the line")
        ok, say = V(d, "main", "p3", [by(h1, base)])
        check("a test under tests/ and a doc after the line keep it", ok, True, say)
        run("reset", "-q", "--hard", merged)
        write(lib, open(os.path.join(d, lib)).read().replace("fn t() {", "fn t() { let y = 2;"), "mod tests after the line", "w")
        ok, say = V(d, "main", "p3", [by(h1, base)])
        check("a change in mod tests after the line needs a new one", ok, False, say)
        run("reset", "-q", "--hard", merged)
        write("snowglob/Cargo.lock", "# changed\n", "the workspace after the line")
        ok, say = V(d, "main", "p3", [by(h1, base)])
        check("a change of Cargo.lock after the line needs a new one", ok, False, say)
        write(lib, "pub fn d() {}\n", "more product")
        ok, say = V(d, "main", "p3", [by(h1, base)])
        check("a change of the code after the line", ok, False, say)

        # A merge whose resolution adds code of its own: that needs review, though neither side had it.
        run("checkout", "-q", "-B", "m", base)
        write("snowglob/crates/net/tests/w.rs", "#[test] fn w() {}\n", "a test")
        run("merge", "-q", "--no-commit", "main")
        os.makedirs(os.path.join(d, "snowglob/crates/dome/src"), exist_ok=True)
        with open(os.path.join(d, "snowglob/crates/dome/src/lib.rs"), "w") as f:
            f.write("pub fn sneaked() {}\n")
        run("add", "-A")
        run("commit", "-q", "-m", "merge main")
        ok, say = V(d, "main", "m", [])
        check("code slipped into a merge's resolution", ok, False, say)

        # Old heads that can't be fetched.
        ok, say = V(d, "main", "p", [by("ab" * 20, base)], fetch=lambda sha: None)
        check("an old head that can't be fetched", ok, False, say)
        check("  ... and it says so", any("can't be fetched" in s for s in say), True, say)
        ok, say = V(d, "main", "p", [by("ab" * 20, base), by(h1, base)], fetch=lambda sha: None)
        check("an unfetchable line and a good one", ok, True, say)

        # An older clearance: only what changed in the reviewed code since then needs review (the interdiff), and nothing if that is
        # nothing. On a main of their own (m2), from the base.
        st = "snowglob/crates/storage/src/lib.rs"
        body = lambda i, new: (lambda t: t.replace(f"pub fn l{i}() {{\n    work();", f"pub fn l{i}() {{\n    {new};", 1))
        run("checkout", "-q", "-B", "m2", base)
        run("checkout", "-q", "-B", "q", base)
        write(st, body(5, "work2()")(long), "the change", "w")
        write("snowglob/docs/A.md", "pr\n", "a doc")
        cleared = run("rev-parse", "HEAD").strip()
        tip = lambda: run("rev-parse", "HEAD").strip()
        def judged(head, main="m2"):
            ok, say = V(d, main, head, [by(cleared, base)])
            shown = [x[4:] for x in say if x.startswith("    ")]
            return ok, say, shown
        # Moved alone: main put lines before it, and the change is the same with other line numbers.
        run("checkout", "-q", "m2")
        write(st, "pub fn first() {}\n" + long, "main moves the file", "w")
        run("checkout", "-q", "-B", "q2", "m2")
        run("cherry-pick", f"{base}..{cleared}")
        ok, say, shown = judged(tip())
        check("rebased, the change of the reviewed code the same", ok, True, say)
        # More after the line: the interdiff shows that, and not what was cleared.
        write(st, body(30, "work3()")(open(os.path.join(d, st)).read()), "more", "w")
        ok, say, shown = judged(tip())
        check("more after the line: needs review", ok, False, say)
        check("  ... of the change since alone", (any("work3" in x for x in shown), any("work2" in x for x in shown)), (True, False), say)
        check("  ... and says so", "the change since " + cleared[:12] in say[-1], True, say)
        check("  ... with nothing that can be pasted", any(LINE.fullmatch(x) for x in say), False, say)
        # A conflict with main, resolved in the reviewed file: the hunks of the resolution, not the whole change.
        run("checkout", "-q", "-B", "m3", base)
        write(st, long.replace("pub fn l5() {", "pub fn l5() -> () {", 1), "main changes the same lines", "w")
        run("checkout", "-q", "-B", "q3", cleared)
        r = subprocess.run(["git", "-C", d, "merge", "-q", "--no-edit", "m3"], capture_output=True, text=True)
        check("  (the merge conflicts, or this shows nothing)", r.returncode != 0, True, [r.stdout + r.stderr])
        with open(os.path.join(d, st), "w") as f:
            f.write(body(5, "work2()")(long).replace("pub fn l5() {", "pub fn l5() -> () {", 1))
        run("add", st)
        run("commit", "-q", "--no-edit")
        ok, say, shown = judged(tip(), "m3")
        check("a conflict resolved in the reviewed file: needs review", ok, False, say)
        check("  ... of its hunks", (any("-> ()" in x for x in shown), any("work3" in x for x in shown), sum(x.strip() == "@@" for x in shown)), (True, False, 2), say)
        # A rebase whose conflict is outside the reviewed code alone: still cleared.
        run("checkout", "-q", "-B", "m4", base)
        write("snowglob/docs/A.md", "main\n", "main changes the doc")
        run("checkout", "-q", "-B", "q4", "m4")
        r = subprocess.run(["git", "-C", d, "cherry-pick", f"{base}..{cleared}"], capture_output=True, text=True)
        check("  (the rebase conflicts, or this shows nothing)", r.returncode != 0, True, [r.stdout + r.stderr])
        with open(os.path.join(d, "snowglob/docs/A.md"), "w") as f:
            f.write("main and pr\n")
        run("add", "snowglob/docs/A.md")
        subprocess.run(["git", "-C", d, "-c", "core.editor=true", "cherry-pick", "--continue"], capture_output=True, check=True)
        ok, say, shown = judged(tip(), "m4")
        check("rebased, the conflict only in a doc", ok, True, say)
        # A module for tests alone changed after the line: no new review.
        run("checkout", "-q", "-B", "q5", cleared)
        write("snowglob/crates/dome/src/testwait.rs", "pub fn wait() {}\n", "a test module after the line", "w")
        ok, say, shown = judged(tip())
        check("a #[cfg(test)] module after the line keeps it", ok, True, say)

    # The brace scanner on its own.
    check("braces: a string with a brace", test_spans('#[cfg(test)]\nmod tests {\n  let s = "}";\n}\n'), [(1, 4)])
    check("braces: a char and a raw string", test_spans("#[cfg(test)]\nmod tests {\n  let c = '{'; let r = r#\"}\"#;\n}\n"), [(1, 4)])
    check("braces: an open comment", braces("/* {"), None)

    print("review.py: ALL AS EXPECTED" if not bad else f"review.py: WRONG: {', '.join(bad)}")
    return 1 if bad else 0


if __name__ == "__main__":
    a = sys.argv[1:]
    if a == ["--self-test"]:
        sys.exit(self_test())
    if len(a) in (4, 6) and a[0] == "--repo" and a[2] == "--pr" and (len(a) == 4 or a[4] == "--status"):
        sys.exit(ci(a[1], a[3], a[5] if len(a) == 6 else None))
    sys.exit(__doc__)
