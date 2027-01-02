#!/usr/bin/env python3
"""Every `unsafe` in the code that the server is built from has an entry in docs/UNSAFE.md: what it rests on and where that is checked.

usage: unsafe-list.py [--update | --plant | --count]

The code: src/ and build.rs of the crates that `snowglob` (base-server's program) is built from, CRATES, without the tests (items under
`#[cfg(test)]`, `#[cfg(kani)]` or `#[cfg(verus_keep_ghost)]`, and files that only a test module names, with their directories; a file that
a module of the program names too is the program's). CRATES must be what the manifests say base-server depends on, and no module of the
program may come from outside its crate's src/ (`#[path]`, `include!`), except the generated files INCLUDES names.
Each `unsafe` there is one site: a block, an `unsafe fn`
(its whole body is unsafe in this edition), an `unsafe impl`, an `unsafe trait`, an `unsafe extern` block or an `#[unsafe(..)]` attribute.
A site is named by its file, the items around it (`Type::function`) and a mark: the first 8 hex digits of SHA-256 of its text without
comments (strings kept), with all white space as one blank; inside `macro_rules!`, of the whole macro. Moving a site within its function keeps its entry; a new site, one moved to another
function or file, and one whose text changed have none, and the check fails until a person has read it and written its row.

docs/UNSAFE.md has a section `## FILE` for each file with a table: where, kind, mark, the invariant, and where it is checked. The last
column names tests, proofs or switches (`PK_...`) in backquotes, each of which must be found in the sources, or says `by reading only`.
The check fails on a site without a row, a row without a site, a row that says TODO or is empty, a name it can't find, and counts at
the top of the file that are not those of the rows.
--update writes the file anew: the rows of sites that are still there are kept, new sites get a row that says TODO (a changed one keeps
its old text behind TODO), and the counts are written. Only then read and fill in what it added.
--plant is the control: each fault, put into a copy of the sources, must be found: a new block, a block moved to another function, a
block whose text changed, a block in a file without a section, a row that names nothing in the sources, one that says TODO, and
counts that are wrong, a crate of the program missing from CRATES, a module whose file isn't there (also one whose path is set under `cfg_attr`), a
module or an `include!` from outside src/, a generated include that
INCLUDES doesn't name or whose build.rs says `unsafe`, a change in what a macro wraps in `unsafe`, and a file of the program beside a
test module of its name. A block in a test module, in a comment or in a string, and one moved within its function, must not be.
--count prints the counts.
"""
import collections, functools, hashlib, os, re, shutil, sys, tempfile, tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LIST = "docs/UNSAFE.md"
# What the program `snowglob` (crates/base-server) is built from of this workspace, by its dependencies and build dependencies:
# `shipped` reads it from the manifests (what `cargo metadata` resolves, but without cargo, so that the job without Rust runs it too), and
# the check fails where they differ.
# pk and agent are test and benchmark programs, not shipped.
PROGRAM = "snowglob-base-server"
# Code that `include!` brings in from outside src/, and why no `unsafe` comes with it. Anything else from outside src/ fails the check.
INCLUDES = {
    ("crates/base-server/src/api/mod.rs", 'concat!(env!("OUT_DIR"), "/console.rs")'): "a table of the console's files, written by build.rs",
    ("crates/flurry/src/place.rs", 'concat!(env!("OUT_DIR"), "/abi.rs")'): "constants of dome/stub/abi.h, written by build.rs",
}
CRATES = ("base-edge", "base-sched", "base-server", "crystal", "dome", "flake", "flurry", "fs", "glint", "mold", "net", "seal", "storage")
READING = "by reading only"
# A row that starts so counts with those by reading only.
UNSETTLED = "not settled by reading"
HEAD = "| Where | Kind | Mark | Invariant | Checked by |"
# As the compiler splits it: whatever comes first counts. A word is taken whole, so that the quote behind it is seen as its string's.
TOKEN = re.compile(r'''(//[^\n]*)|(/\*)|((?:br|cr|r)(\#*)".*?"\4|[bc]?"(?:\\.|[^"\\])*")|(b?'(?:\\.[^'\n]*|[^'\\\n])')|'\w+|\w+''', re.S)


@functools.lru_cache(maxsize=None)
def bare(text, strings=False):
    """Without comments, and without strings and characters unless `strings`, each character in its place (as scripts/surface.py)."""
    out, at = [], 0
    while m := TOKEN.search(text, at):
        end = m.end()
        if m[2]:
            deep = 1
            while deep and (c := re.compile(r"/\*|\*/").search(text, end)):
                deep, end = deep + (1 if c[0] == "/*" else -1), c.end()
            end = len(text) if deep else end
        out.append(text[at:m.start()])
        gone = m[1] or m[2] or (m[3] or m[5]) and not strings
        out.append(re.sub(r"[^\n]", " ", text[m.start():end]) if gone else text[m.start():end])
        at = end
    return "".join(out) + text[at:]


def close(text, at):
    """The end of the bracket that opens at `at`."""
    deep = 0
    for i in range(at, len(text)):
        deep += (text[i] in "({[") - (text[i] in ")}]")
        if deep == 0:
            return i + 1
    return len(text)


def opens(text, at):
    """The first `{` or `;` after `at` outside of brackets (`-> [u8; N] {`), or None."""
    deep = 0
    for i in range(at, len(text)):
        c = text[i]
        if c in "([":
            deep += 1
        elif c in ")]":
            deep -= 1
        elif deep <= 0 and c in "{;":
            return i
    return None


def blank(text, a, b):
    return text[:a] + re.sub(r"[^\n]", " ", text[a:b]) + text[b:]


# Items that the program is built without: tests, proofs (Kani) and what only Verus reads.
NOT_BUILT = r"(?:test|kani|verus_keep_ghost|all\((?:test|kani|verus_keep_ghost)\b[^\]]*)"
TEST = re.compile(r"#\[cfg\(" + NOT_BUILT + r"\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([a-z]*\))?\s+)?(mod|fn|use|const|static|impl|struct|enum|include)\b\s*(\w*)")


@functools.lru_cache(maxsize=None)
def product(text):
    """Without comments, strings and the items that the program is built without."""
    text = bare(text)
    while m := TEST.search(text):
        semi, brace = text.find(";", m.end()), text.find("{", m.end())
        end = semi + 1 if 0 <= semi and (brace < 0 or semi < brace) else close(text, brace)
        text = blank(text, m.start(), end)
    return text


MOD = re.compile(r"((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;")
PATH = re.compile(r'#\[path\s*=\s*"([^"]*)"\s*\]')


def modules(root, f):
    """The files that `f` declares as modules: [(file, built)], `built` false for a test module. A `#[path]` is followed."""
    raw = open(os.path.join(root, f)).read()
    if not MOD.search(raw):
        return []
    text = bare(raw, strings=True)
    here = os.path.dirname(f) if os.path.basename(f) in ("lib.rs", "main.rs", "mod.rs") else f[:-3]
    out = []
    for m in MOD.finditer(text):
        built = not re.search(r"#\[cfg\(" + NOT_BUILT + r"\)\]", m[1])
        if re.search(r"#\[cfg_attr\([^\]]*\bpath\s*=", m[1]):
            # Which file it is depends on the build: name none, so that the check fails.
            out.append((f"{here}/{m[2]} (a path under cfg_attr)", built))
        elif p := PATH.search(m[1]):
            out.append((os.path.normpath(os.path.join(os.path.dirname(f), p[1])), built))
        else:
            out.append((f"{here}/{m[2]}.rs" if os.path.exists(os.path.join(root, f"{here}/{m[2]}.rs")) else f"{here}/{m[2]}/mod.rs", built))
    return out


def sources(root):
    """The files of CRATES, without those that are only test modules. A file that a test module and a module of the program both
    name (`#[cfg(test)] #[path = ..] mod x;` beside `#[cfg(not(test))] mod x;`) is the program's."""
    out = []
    for c in CRATES:
        top = os.path.join(root, "crates", c)
        if os.path.exists(os.path.join(top, "build.rs")):
            out.append(f"crates/{c}/build.rs")
        for d, dirs, files in os.walk(os.path.join(top, "src")):
            dirs.sort()
            out += [os.path.relpath(os.path.join(d, f), root) for f in sorted(files) if f.endswith(".rs")]
    decl = [x for f in out if not f.endswith("build.rs") for x in modules(root, f)]
    built = {f for f, b in decl if b}
    tests = {f for f, b in decl if not b} - built
    # A test module's file, and whatever lies in its directory.
    dirs = {t[:-len("mod.rs")] if t.endswith("/mod.rs") else t[:-3] + "/" for t in tests}
    return [f for f in out if f not in tests and not any(f.startswith(d) and f not in built for d in dirs)]


# Items with a body that name what is in them. An `impl` block stands at the start of its line; `impl Trait` as a type doesn't.
ITEM = re.compile(r"\b(fn|mod|trait)\s+(\w+)|^[ \t]*(?:unsafe[ \t]+)?(impl)\b|\bmacro_rules!\s*(\w+)", re.M)


def type_of(head):
    """impl<T> Trait<U> for Type<V> where ..  ->  Type"""
    head = re.sub(r"\bwhere\b.*", "", head, flags=re.S)
    depth, s = 0, []
    for i, ch in enumerate(head):  # without generics; `->` is no bracket
        if ch == ">" and i and head[i - 1] == "-":
            s.append(" ")
            continue
        depth += (ch == "<") - (ch == ">")
        s.append(ch if depth <= 0 and ch not in "<>" else " ")
    words = "".join(s).split()
    return words[-1].split("::")[-1].lstrip("&*") if words else "?"


def items(text):
    """Each named item with a body: (start of its body, end, name)."""
    out = []
    for m in ITEM.finditer(text):
        at = m.end()
        if m[1] == "fn":
            p = text.find("(", at)
            if p < 0:
                continue
            at = close(text, p)
        o = opens(text, at)
        if o is None or text[o] == ";":
            continue
        name = type_of(text[m.end():o]) if m[3] else (m[2] or m[4] + "!")
        out.append((o, close(text, o), name))
    return out


SITE = re.compile(r"\bunsafe\b")


def sites(root, f):
    """(where, kind, mark, line) of each site of file `f`."""
    raw = open(os.path.join(root, f)).read()
    if not SITE.search(raw):
        return []
    text = product(raw)
    # The mark is taken from the text with its strings: a path or a name in a call is part of what was read.
    marked = bare(raw, strings=True)
    body = items(text)
    out = []
    for m in SITE.finditer(text):
        rest = text[m.end():].lstrip()
        at = len(text) - len(rest)
        own = None
        if rest.startswith("{"):
            kind, end = "block", close(text, at)
        elif rest.startswith("("):  # #[unsafe(no_mangle)]
            kind, end = "attribute", close(text, at)
        elif re.match(r"(?:extern\s+)?fn\s*\(", rest):  # a type: unsafe fn(..), unsafe extern "C" fn(..)
            continue
        elif n := re.match(r"(?:extern\s+)?fn\s+(\w+)", rest):
            kind, own = "fn", n[1]
            o = opens(text, close(text, text.find("(", at)))
            end = close(text, o) if text[o] == "{" else o + 1
        elif re.match(r"extern\s*\{", rest):
            kind, end = "extern", close(text, text.find("{", at))
        elif n := re.match(r"(impl|trait)\b", rest):
            kind = n[1]
            o = opens(text, at)
            end = close(text, o) if text[o] == "{" else o + 1
            own = " ".join(text[m.start():o].split())
        else:
            kind, end = "other", m.end()
        inside = [(s, e, n) for s, e, n in body if s < m.start() < e]
        around = [n for _, _, n in inside] + ([own] if own else [])
        # In a macro the keyword may stand before what the macro is given (`unsafe $b`): the mark is the whole macro's.
        macro = [(s, e) for s, e, n in inside if n.endswith("!")]
        if macro:
            end = max(end, macro[-1][1])
            start = macro[-1][0]
        else:
            start = m.start()
        where = "::".join(around) or "(file)"
        mark = hashlib.sha256(" ".join(marked[start:end].split()).encode()).hexdigest()[:8]
        out.append((where, kind, mark, text.count("\n", 0, m.start()) + 1))
    return out


def found(root):
    return {f: sites(root, f) for f in sources(root)}


def shipped(root):
    """The folders below crates/ of the workspace crates that PROGRAM depends on, however far away (normal and build dependencies, for
    every target, optional ones too), read from the manifests."""
    top = tomllib.load(open(os.path.join(root, "Cargo.toml"), "rb"))
    paths = {n: d.get("path") for n, d in top.get("workspace", {}).get("dependencies", {}).items() if isinstance(d, dict)}
    dirs = {}
    for d in sorted(os.listdir(os.path.join(root, "crates"))):
        m = os.path.join(root, "crates", d, "Cargo.toml")
        if os.path.exists(m):
            t = tomllib.load(open(m, "rb"))
            dirs[t["package"]["name"]] = (d, t)

    def needs(t):
        tables = [t.get(k, {}) for k in ("dependencies", "build-dependencies")]
        tables += [v.get(k, {}) for v in t.get("target", {}).values() for k in ("dependencies", "build-dependencies")]
        for table in tables:
            for name, spec in table.items():
                spec = spec if isinstance(spec, dict) else {}
                name = spec.get("package", name)
                if name in dirs and (spec.get("path") or spec.get("workspace") and paths.get(name)):
                    yield name

    seen, todo = set(), [PROGRAM]
    while todo:
        n = todo.pop()
        if n not in seen:
            seen.add(n)
            todo += needs(dirs[n][1])
    return {dirs[n][0] for n in seen}


INCLUDE = re.compile(r"\binclude!\s*\(")


def outside(root, files):
    """Code that a file of the program takes from outside its crate's src/, by `#[path]` or `include!`, and INCLUDES doesn't name."""
    out = []
    for f in files:
        if f.endswith("build.rs"):
            continue
        src = f.split("/src/")[0] + "/src/"
        for t, built in modules(root, f):
            if built and not t.startswith(src):
                out.append(f"{f}: a module of the program in {t}, outside {src}: not looked at for `unsafe`")
            elif built and not os.path.exists(os.path.join(root, t)):
                out.append(f"{f}: a module of the program in {t}, which is not there: where its file is can't be told, so it isn't looked at for `unsafe`")
        raw = open(os.path.join(root, f)).read()
        if "include!" not in raw:
            continue
        text, kept = product(raw), bare(raw, strings=True)
        for m in INCLUDE.finditer(text):
            arg = kept[m.end():close(kept, m.end() - 1) - 1].strip()
            lit = re.fullmatch(r'"([^"]*)"', arg)
            at = os.path.normpath(os.path.join(os.path.dirname(f), lit[1])) if lit else None
            if (f, arg) in INCLUDES or at and at.startswith(src):
                continue
            out.append(f"{f}: `include!({arg})` takes code from outside {src}: not looked at for `unsafe` (or name it in INCLUDES)")
    return out


Row = collections.namedtuple("Row", "where kind mark invariant checked")


def read(path):
    """The text before the first section, the prose of each section, and the rows: {file: (prose, [Row])}."""
    intro, sections, at = [], collections.OrderedDict(), None
    if not os.path.exists(path):
        return "", sections
    for line in open(path):
        if line.startswith("## crates/"):
            at = line[3:].strip()
            sections[at] = ([], [])
            continue
        if at is None:
            intro.append(line)
        elif line.startswith("| `"):
            cells = [c.strip() for c in line.strip().strip("|").split(" | ")]
            if len(cells) != 5:
                sys.exit(f"{LIST}: a row of {at} that doesn't have 5 cells: {line.strip()}")
            sections[at][1].append(Row(cells[0].strip("`"), cells[1], cells[2].strip("`"), cells[3], cells[4]))
        elif line.strip() not in (HEAD, "|---|---|---|---|---|"):
            sections[at][0].append(line)
    return "".join(intro), sections


def tally(sections):
    rows = [r for _, rs in sections.values() for r in rs]
    reading = sum(r.checked.lower().startswith((READING, UNSETTLED)) for r in rows)
    return len(rows), len(rows) - reading, reading


def counts_line(sections):
    n, checked, reading = tally(sections)
    return (f"<!-- counts: written by scripts/unsafe-list.py -->\n**{n} sites** in {len(sections)} files: {checked} with a test, a proof "
            f"or a switch named beside them, {reading} {READING} or {UNSETTLED}.\n")


@functools.lru_cache
def words(root):
    """Every word of the sources outside docs/, for the names in the last column."""
    seen = set()
    for d, dirs, files in os.walk(root):
        dirs[:] = [x for x in dirs if x not in ("target", ".git", "docs", "node_modules")]
        for f in files:
            if f.endswith((".rs", ".py", ".sh", ".c", ".h", ".toml")) and os.path.join(d, f) != os.path.abspath(__file__):
                try:
                    seen |= set(re.findall(r"\w+", open(os.path.join(d, f), errors="replace").read()))
                except OSError:
                    pass
    return seen


def problems(root, names=None):
    """What is wrong. Names in the last column are looked for in the sources under `names` (the tree itself, if not given)."""
    have, (intro, sections) = found(root), read(os.path.join(root, LIST))
    out = []
    if (s := shipped(root)) != set(CRATES):
        out.append(f"CRATES in scripts/unsafe-list.py is not what {PROGRAM} is built from: {', '.join(sorted(s))}")
    out += outside(root, sources(root))
    for (f, _), why in INCLUDES.items():
        build = os.path.join(root, f.split("/src/")[0], "build.rs")
        if os.path.exists(build) and SITE.search(open(build).read()):
            out.append(f"{f}: its build.rs, which writes what it includes ({why}), has the word `unsafe`: look at what it writes")
    for f in sorted(set(have) | set(sections)):
        code = collections.Counter((w, k, m) for w, k, m, _ in have.get(f, []))
        listed = collections.Counter((r.where, r.kind, r.mark) for r in sections.get(f, ([], []))[1])
        told = collections.Counter()
        for w, k, m, line in have.get(f, []):
            told[w, k, m] += 1
            if told[w, k, m] > listed[w, k, m]:
                out.append(f"{f}:{line}: an `unsafe` {k} in {w} (mark {m}) has no row in {LIST}")
        for (w, k, m), c in listed.items():
            if c > code[w, k, m]:
                out.append(f"{LIST}: {f}: the row of {w} ({k}, mark {m}) names no site there: moved, changed or gone")
    seen = words(names or root)
    for f, (_, rows) in sections.items():
        for r in rows:
            if "TODO" in r.invariant or "TODO" in r.checked or not r.invariant or not r.checked:
                out.append(f"{LIST}: {f}: {r.where} ({r.mark}): not read yet (TODO or empty)")
                continue
            names = re.findall(r"`([^`]+)`", r.checked)
            if not names and not r.checked.lower().startswith(READING):
                out.append(f"{LIST}: {f}: {r.where} ({r.mark}): names no test, proof or switch in backquotes, and doesn't say '{READING}'")
            for n in names:
                last = re.sub(r"\.(rs|sh|py)$", "", n.split("::")[-1].split("/")[-1])
                if any(w not in seen for w in re.findall(r"\w+", last)):
                    out.append(f"{LIST}: {f}: {r.where} ({r.mark}): `{n}` is found nowhere in the sources")
    if counts_line(sections) not in intro:
        out.append(f"{LIST}: the counts at the top are not those of the rows: run scripts/unsafe-list.py --update")
    return out


def update(root):
    have, (intro, sections) = found(root), read(os.path.join(root, LIST))
    out = [re.sub(r"<!-- counts:.*?-->\n[^\n]*\n", "", intro, flags=re.S)]
    new = collections.OrderedDict()
    for f in sorted(have):
        prose, rows = sections.get(f, ([], []))
        pool = list(rows)
        kept = []
        for w, k, m, _ in have[f]:
            r = next((r for r in pool if (r.where, r.kind, r.mark) == (w, k, m)), None)
            if r is None:
                old = next((r for r in pool if (r.where, r.kind) == (w, k)), None)
                r = Row(w, k, m, "TODO" + (f" (changed; was: {old.invariant})" if old else ""), "TODO" + (f" (was: {old.checked})" if old else ""))
                if old:
                    pool.remove(old)
            else:
                pool.remove(r)
            kept.append(r)
        if kept:
            new[f] = (prose, kept)
    text = out[0].rstrip("\n") + "\n\n" + counts_line(new)
    for f, (prose, rows) in new.items():
        text += f"\n## {f}\n" + ("".join(prose).rstrip("\n") + "\n" if "".join(prose).strip() else "\n")
        text += HEAD + "\n|---|---|---|---|---|\n"
        text += "".join(f"| `{r.where}` | {r.kind} | `{r.mark}` | {r.invariant} | {r.checked} |\n" for r in rows)
    with open(os.path.join(root, LIST), "w") as o:
        o.write(text.replace("\n\n\n", "\n\n"))


def plant():
    """Each fault, in a copy of the tree, must be found; what isn't product code must not be."""
    have, (_, sections) = found(ROOT), read(os.path.join(ROOT, LIST))
    # A file with a block and at least two functions; its first block, and a function that doesn't hold it.
    f, text, u, other = None, "", None, None
    for f in (f for f, s in have.items() if f in sections and any(k == "block" for _, k, _, _ in s)):
        text = open(os.path.join(ROOT, f)).read()
        src = product(text)
        u = next(m for m in SITE.finditer(src) if src[m.end():].lstrip().startswith("{"))
        fns = [(o, close(src, o)) for o, _, n in [(s_, e, n) for s_, e, n in items(src)] if src[o] == "{"]
        other = next((o for o, e in fns if not o < u.start() < e and o > 0 and re.search(r"\bfn\s+\w+[^{]*$", src[max(0, o - 300):o])), None)
        if other is not None:
            break
    end = close(product(text), product(text).index("{", u.end()))
    block, bad = text[u.start():end], []
    empty = next(x for x in sources(ROOT) if x not in sections and re.search(r"\bfn\s", open(os.path.join(ROOT, x)).read()))
    # A row that names a test, and one more row.
    named = next(r for _, rs in sections.values() for r in rs if "`" in r.checked and not r.checked.lower().startswith(READING))
    row = lambda r: f"| `{r.where}` | {r.kind} | `{r.mark}` | {r.invariant} | {r.checked} |"

    def run(name, change, expect):
        with tempfile.TemporaryDirectory() as tmp:
            for c in CRATES:
                shutil.copytree(os.path.join(ROOT, "crates", c), os.path.join(tmp, "crates", c), ignore=shutil.ignore_patterns("target"))
            os.makedirs(os.path.join(tmp, "docs"))
            shutil.copy(os.path.join(ROOT, LIST), os.path.join(tmp, LIST))
            shutil.copy(os.path.join(ROOT, "Cargo.toml"), tmp)
            for c in os.listdir(os.path.join(ROOT, "crates")):
                if c not in CRATES and os.path.exists(os.path.join(ROOT, "crates", c, "Cargo.toml")):
                    os.makedirs(os.path.join(tmp, "crates", c))
                    shutil.copy(os.path.join(ROOT, "crates", c, "Cargo.toml"), os.path.join(tmp, "crates", c))
            change(tmp)
            got = problems(tmp, names=ROOT)
            if expect is None and got:
                bad.append(f"{name}: found, but should not be: " + "; ".join(got[:3]))
            elif expect is not None and not any(re.search(expect, g) for g in got):
                bad.append(f"{name}: not found" + (f" (only: {'; '.join(got[:3])})" if got else ""))

    def edit(path, fun):
        def go(tmp):
            with open(os.path.join(tmp, path)) as i:
                t = i.read()
            with open(os.path.join(tmp, path), "w") as o:
                o.write(fun(t))
        return go

    inside = lambda t, at, s: t[:at + 1] + s + t[at + 1:]
    run("the sources as they are", lambda tmp: None, None)
    run("a new block", edit(f, lambda t: inside(t, other, "\n    let _ = unsafe { core::ptr::read_volatile(&0u8) };")), "has no row")

    def moved(t):
        # Out of its function, into another: the later place first, so the earlier one stays where it was.
        if other > u.start():
            t = inside(t, other, "\n    let _ = || " + block + ";")
            return t[:u.start()] + "()" + t[end:]
        t = t[:u.start()] + "()" + t[end:]
        return inside(t, other, "\n    let _ = || " + block + ";")
    run("a block moved to another function", edit(f, moved), "has no row")
    run("a block whose text changed", edit(f, lambda t: t[:u.start()] + block.replace("{", "{ let _planted = 1;", 1) + t[end:]), "names no site")

    def string(tmp):
        # A block with a string, read and written down; then only its string changes.
        edit(f, lambda t: t[:u.start()] + block.replace("{", "{ let _ = \"planted\";", 1) + t[end:])(tmp)
        update(tmp)
        edit(LIST, lambda t: t.replace("TODO", "read"))(tmp)
        edit(f, lambda t: t.replace("\"planted\"", "\"changed\"", 1))(tmp)
    run("a string in a block that changed", string, "names no site")
    run("a block in a file without a section", edit(empty, lambda t: t + "\nfn planted() -> u8 { unsafe { core::ptr::read_volatile(&0u8) } }\n"), "has no row")
    run("a row that names a test that is nowhere", edit(LIST, lambda t: t.replace(row(named), row(named._replace(checked=f"`planted_{os.getpid()}_nowhere`")), 1)), "found nowhere")
    run("a row that says TODO", edit(LIST, lambda t: t.replace(row(named), row(named._replace(invariant="TODO")), 1)), "not read yet")
    run("counts that are not those of the rows", edit(LIST, lambda t: re.sub(r"\*\*(\d+) sites\*\*", lambda m: f"**{int(m[1]) + 1} sites**", t, 1)), "counts at the top")
    run("a crate of the program that CRATES doesn't name", edit("crates/base-server/Cargo.toml",
        lambda t: t.replace("[dependencies]\n", "[dependencies]\nagent = { path = \"../agent\" }\n", 1)), "is not what")
    run("a module of the program outside src/", edit(f, lambda t: t + "\n#[path = \"../../noise.rs\"]\nmod planted_outside;\n"), "outside")
    run("a module whose file isn't there", edit(f, lambda t: t + "\nmod planted_missing;\n"), "which is not there")
    run("a module whose path is set under cfg_attr", edit(f, lambda t: t + '\n#[cfg_attr(not(test), path = "auth.rs")]\nmod planted_attr;\n'),
        "which is not there")
    run("code included from outside src/", edit(f, lambda t: t + "\ninclude!(\"../../../verify/place/spec.rs\");\n"), "outside")
    run("generated code that INCLUDES doesn't name", edit(f, lambda t: t + '\ninclude!(concat!(env!("OUT_DIR"), "/planted.rs"));\n'), "outside")
    run("a build.rs that writes `unsafe` into what is included", edit("crates/flurry/build.rs", lambda t: t + "\n// unsafe\n"), "has the word")

    def macro(tmp):
        # A macro that puts `unsafe` before what it is given, read and written down; then only what it wraps changes.
        edit(f, lambda t: t + "\nmacro_rules! planted { ($b:block) => { unsafe $b }; }\n")(tmp)
        update(tmp)
        edit(LIST, lambda t: t.replace("TODO", "read"))(tmp)
        edit(f, lambda t: t.replace("=> { unsafe $b }", "=> { let _p = 1; unsafe $b }", 1))(tmp)
    run("what a macro wraps in `unsafe` changed", macro, "names no site")

    def shadow(tmp):
        # A file of the program that a test module of the same name, with a path of its own, would hide.
        lib = "crates/base-edge/src/lib.rs"
        edit(lib, lambda t: t + "\n#[cfg(test)]\n#[path = \"planted_t.rs\"]\nmod planted;\n#[cfg(not(test))]\nmod planted;\n")(tmp)
        for n, body in (("planted.rs", "pub fn p() -> u8 { unsafe { core::ptr::read_volatile(&0u8) } }\n"), ("planted_t.rs", "")):
            with open(os.path.join(tmp, "crates/base-edge/src", n), "w") as o:
                o.write(body)
    run("a file of the program beside a test module of its name", shadow, "planted.rs:1: an `unsafe` block")
    run("a block in a test module", edit(f, lambda t: t + "\n#[cfg(test)]\nmod planted {\n    fn p() -> u8 { unsafe { core::ptr::read_volatile(&0u8) } }\n}\n"), None)
    run("a block in a comment and in a string", edit(f, lambda t: t + "\n// unsafe { x }\nconst PLANTED: &str = \"unsafe { y }\";\n"), None)
    run("a block moved within its function", edit(f, lambda t: t[:u.start()] + "\n\n" + block + t[end:]), None)
    if bad:
        sys.exit("unsafe-list.py --plant: the control failed:\n  " + "\n  ".join(bad))
    print(f"unsafe-list.py --plant: each fault was found, and nothing else ({f}, {empty})")


if __name__ == "__main__":
    if "--plant" in sys.argv:
        plant()
    elif "--update" in sys.argv:
        update(ROOT)
        print(f"unsafe-list.py: {LIST} written; read every row that says TODO")
    elif "--count" in sys.argv:
        n, checked, reading = tally(read(os.path.join(ROOT, LIST))[1])
        print(f"{n} sites: {checked} with a test, proof or switch, {reading} {READING}")
    elif len(sys.argv) > 1:
        sys.exit(__doc__)
    else:
        p = problems(ROOT)
        for x in p:
            print(x)
        if p:
            sys.exit(f"unsafe-list.py: {len(p)} problems; see {LIST} and the usage: scripts/unsafe-list.py --help")
        print(f"unsafe-list.py: every unsafe site has its row ({tally(read(os.path.join(ROOT, LIST))[1])[0]})")
