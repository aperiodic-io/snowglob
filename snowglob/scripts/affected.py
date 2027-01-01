#!/usr/bin/env python3
"""Which crates have to be tested again after a change: those it touches, and all that depend on them, tests and build scripts included.

  affected.py [--tree DIR] [--table-of REF] (--diff A B | --stdin | PATH...)
  affected.py --self-test

  affected.py --images ...   the same arguments: `yes` or `no`, whether the tests with real images are for this change
Prints one line: `all`, `none`, or names of folders below crates/, with commas between them. Paths are those of the repository (snowglob/...).
The graph is cargo's own (`cargo metadata`, of DIR, by default this tree). affected.txt says what files outside of the crates belong to,
read from REF if one is given. It errs on the side of `all`: a file that nobody named, a table or a graph that can't be read.
"""
import argparse
import fnmatch
import json
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
TABLE = "snowglob/scripts/affected.txt"
# The real images are run before a landing for changes to these only; for every other change at night.
IMAGES = {"base-server", "mold", "flurry", "crystal"}
ALONE = ("tests", "examples", "benches")  # compiled into no other crate
# What rustc reads besides the crate's own files, and what a build script names with `..` or a test with CARGO_MANIFEST_DIR.
TAKES = re.compile(r'\binclude(?:_str|_bytes)?!\s*\(\s*"([^"]+)"|#\[\s*path\s*=\s*"([^"]+)"|"(/?(?:\.\./)+[^"*]*[^"*./])"')
# A build script that goes through folders of other crates (`join("..").join("flake/src")`).
NAMED = re.compile(r'"([a-z-]+)/(?:src|stub)[^"]*"')


def git(top, *a):
    return subprocess.run(["git", "-C", str(top), *a], check=True, capture_output=True, text=True, errors="replace").stdout


def rules(text, crates):
    out = []
    for n, l in enumerate(text.splitlines(), 1):
        w = l.split()
        if not w or w[0].startswith("#"):
            continue
        bad = [c for c in w[1:] if c not in crates and c not in ("all", "none")]
        if len(w) < 2 or bad or (len(w) > 2 and {"all", "none"} & set(w[1:])):
            raise ValueError(f"{TABLE}:{n}: not PATTERN CRATE... | all | none: {l}")
        out.append((w[0], tuple(w[1:])))
    return out


def graph(snowglob):
    """{crate: the crates of the workspace that name it as a dependency, of whatever kind and for whatever target}, by folder."""
    r = subprocess.run(["cargo", "metadata", "--no-deps", "--offline", "--format-version", "1"], cwd=snowglob, check=True, capture_output=True, text=True)
    packages = json.loads(r.stdout)["packages"]
    folder = {p["name"]: Path(p["manifest_path"]).parent.name for p in packages}
    users = {f: set() for f in folder.values()}
    for p in packages:
        for d in p["dependencies"]:
            if d.get("path"):
                users[folder[d["name"]]].add(folder[p["name"]])
    return users


def affected(paths, table, users, depend=True):
    """`all`, or the set of crates; without `depend` only those that the change touches."""
    hit, whole = set(), set()
    for path in paths:
        rule = next((r for p, r in table if fnmatch.fnmatchcase(path, p)), None)
        m = re.fullmatch(r"snowglob/crates/([^/]+)/([^/]+)(/.*)?", path)
        if rule == ("none",):
            continue
        if rule and rule != ("all",):
            whole |= set(rule)
        elif rule or not m or m[1] not in users:
            return "all"
        elif m[2] in ALONE and m[3]:
            hit.add(m[1])
        else:
            whole.add(m[1])
    todo = list(whole) if depend else []
    while todo:
        new = users[todo.pop()] - whole
        whole |= new
        todo += new
    hit |= whole
    return "all" if hit == set(users) else hit


def wanted(touched):
    return touched == "all" or bool(touched & IMAGES)


def say(what):
    return what if what == "all" else ",".join(sorted(what)) or "none"

# A path out of the crate that is put together when it runs, which `foreign` can't follow. Files that do it and were looked at: they stay
# below crates/, and go only into folders that NAMED or layout.rs names; room.rs goes up the folders of cgroups. A new one belongs here once affected.txt names what it reads.
CLIMBS = re.compile(r'join\(\s*"\.\."\s*\)|(?:CARGO_MANIFEST_DIR|current_dir\(\))[^;]*\.parent\(\)|\.ancestors\(\)')
LOOKED_AT = {"base-sched/src/room.rs", "base-server/build.rs", "base-server/tests/layout.rs", "scene/build.rs"}


def climbs(text):
    return bool(CLIMBS.search(text))


def foreign(top, users):
    """(crate, file): what the crates' sources take in from outside of their own folder. Only what is there as a file or a folder."""
    for c in sorted(users):
        own = top / "snowglob/crates" / c
        for f in sorted(own.rglob("*.rs")):
            if "target" in f.relative_to(own).parts:
                continue
            text = f.read_text(errors="replace")
            if f.name in ("build.rs", "layout.rs"):
                yield from ((c, f"snowglob/crates/{x}/src/lib.rs", f.relative_to(top)) for x in NAMED.findall(text) if x in users and x != c)
            for names in TAKES.findall(text):
                n = next(x for x in names if x).lstrip("/")
                for base in (f.parent, own, f.with_suffix("")):
                    t = (base / n).resolve()
                    if t.exists() and own not in t.parents and t != own and top / "snowglob/crates" not in (t, *[t] * t.is_dir()) and top in t.parents:
                        for x in [t] if t.is_file() else (y for y in t.rglob("*") if y.is_file()):
                            yield c, str(x.relative_to(top)), f.relative_to(top)
                        break


def self_test(top):
    users = graph(top / "snowglob")
    table = rules((top / TABLE).read_text(), users)
    of = lambda *p: say(affected(p, table, users))
    bad = 0

    def case(ok, what):
        nonlocal bad
        bad += not ok
        print(("ok    " if ok else "WRONG ") + what)

    # A leaf, the root of everything, tests alone, and the server, on which nobody depends.
    for path, want in [
        ("snowglob/crates/base-sched/src/lib.rs", "base-sched,base-server"),
        ("snowglob/crates/base-server/src/front.rs", "base-server"),
        ("snowglob/crates/net/src/dns.rs", "agent,base-server,crystal,mold,net,pk,scene"),
        ("snowglob/crates/net/tests/broker.rs", "net"),
        ("snowglob/crates/crystal/src/kern.rs", "agent,crystal,pk,base-server,scene"),
        ("snowglob/postgres/snowglob.conf", "base-server,scene"),
        ("snowglob/crates/not_run.rs", "all"),
        ("snowglob/crates/net/Cargo.toml", "all"),
        ("snowglob/crates/net/build.rs", "agent,base-server,crystal,mold,net,pk,scene"),
        ("snowglob/crates/nobody/src/lib.rs", "all"),
        ("snowglob/Cargo.lock", "all"),
        ("snowglob/new-folder/x", "all"),
        ("snowglob/docs/x.md", "none"),
    ]:
        ok = sorted(of(path).split(",")) == sorted(want.split(","))
        case(ok, f"{path}: {of(path)}" + ("" if ok else f", not {want}"))
    case(affected(["snowglob/crates/base-sched/src/lib.rs", "snowglob/crates/net/tests/broker.rs"], table, users) == {"net", "base-sched", "base-server"}, "two changes at once")
    case(of("snowglob/docs/x.md", "snowglob/unknown") == "all", "one that nobody named beside one that nobody reads")
    images = lambda p: wanted(affected([p], table, users, False))
    case(images("snowglob/crates/crystal/src/kern.rs") and images("snowglob/tests/native/guest/reads.c") and images("snowglob/unknown") and not images("snowglob/crates/base-sched/src/lib.rs"),
         "real images for a change to crystal, to a program they use and to what nobody named, not for one to base-sched")
    # Dependencies that only tests have (crystal needs oci there) count as well.
    case("crystal" in users["mold"], "a dependency of the tests alone")

    def missed(table):
        out = set()
        for c, x, by in foreign(top, users):
            got = affected([x], table, users)
            if got != "all" and c not in got:
                out.add(f"{x}, which {by} takes in")
        return sorted(out)

    m = missed(table)
    case(not m, f"what crates take in from outside belongs to them{''.join(chr(10) + '        ' + x for x in m[:20])}")
    # The controls: without a line of the table, and without an edge of the graph, it is noticed.
    without = [("snowglob/node/*", ("none",)), *table]
    case(any("node.js" in x for x in missed(without)), "control, a line of the table that forgets the server")
    cut = {k: v - {"flurry"} for k, v in users.items()}
    case("flurry" not in affected(["snowglob/crates/seal/src/lib.rs"], table, cut) and "flurry" in affected(["snowglob/crates/seal/src/lib.rs"], table, users),
         "control, a graph without the edge from engine to seal")
    crates = top / "snowglob/crates"
    new = sorted(r for f in crates.rglob("*.rs") if "target" not in f.parts and (r := str(f.relative_to(crates))).split("/")[0] in users
                 and r not in LOOKED_AT and climbs(f.read_text(errors="replace")))
    case(not new, f"nobody new leaves a crate by a path put together at run time: {', '.join(new) or 'none'}")
    case(climbs('Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("scripts")') and climbs('Path::new(env!("CARGO_MANIFEST_DIR")).parent()') and climbs("current_dir().unwrap().ancestors().nth(2)")
         and climbs("current_dir().unwrap().parent().unwrap().parent()") and not climbs('dir.join("x")'), "control, such a path is seen")
    named = {(c, x) for c, x, _ in foreign(top, users)}
    case(("scene", "snowglob/crates/mold/src/lib.rs") in named and ("flurry", "snowglob/crates/dome/stub/abi.h") in named and ("base-server", "snowglob/console/index.html") in named,
         "control, folders that build scripts go through are seen")
    files = git(top, "ls-files").splitlines()
    for p, _ in table:
        if not any(fnmatch.fnmatchcase(f, p) for f in files):
            case(False, f"{p} names no file of the tree")
    print("ALL AS EXPECTED" if not bad else f"{bad} WRONG")
    return bad != 0


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--tree", type=Path, default=HERE.parent.parent, help="the root of the repository")
    p.add_argument("--table-of", metavar="REF")
    p.add_argument("--diff", nargs=2, metavar=("A", "B"))
    p.add_argument("--stdin", action="store_true")
    p.add_argument("--images", action="store_true")
    p.add_argument("--self-test", action="store_true")
    p.add_argument("paths", nargs="*")
    o = p.parse_args()
    top = o.tree.resolve()
    if o.self_test:
        return self_test(top)
    # An error here ends with "all" and says why: more is run than needed, never less.
    try:
        paths = [x for x in git(top, "diff", "--name-only", "--no-renames", "-z", *o.diff).split("\0") if x] if o.diff else \
            [x for x in sys.stdin.read().splitlines() if x] if o.stdin else o.paths
        users = graph(top / "snowglob")
        text = git(top, "show", f"{o.table_of}:{TABLE}") if o.table_of else (top / TABLE).read_text()
        got = affected(paths, rules(text, users), users, not o.images)
        print(say(got) if not o.images else "yes" if wanted(got) else "no")
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as e:
        print(f"affected.py: all, as {e} {(getattr(e, 'stderr', '') or '').strip()}", file=sys.stderr)
        print("yes" if o.images else "all")
    return 0


if __name__ == "__main__":
    sys.exit(main())
