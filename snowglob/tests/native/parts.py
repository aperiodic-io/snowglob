#!/usr/bin/env python3
"""Select tests/native/test.sh parts for a set of changed files using parts.txt.

  parts.py [--table FILE | --git-ref REF] (--diff A B | --stdin | PATH...)
  parts.py --self-test

Prints:
  all          if any file matches `all`, matches no rule, or the union covers every part
  PART...      space-separated parts in canonical test.sh order
  (empty)      if every file matched `none`, or there were no changed files
"""
import argparse
import fnmatch
import importlib.util
import subprocess
import sys
from pathlib import Path

ALL_PARTS = (
    "evil",
    "snap",
    "control",
    "machines",
    "forks",
    "programs",
    "caps",
    "own",
    "spaces",
    "trace",
    "book",
    "model",
    "sockets",
)
PARTS_REL = "snowglob/tests/native/parts.txt"


def repo_root():
    return Path(__file__).resolve().parents[3]


def parse_table(text, source=PARTS_REL):
    rules = []
    valid = set(ALL_PARTS) | {"all", "none"}
    for n, line in enumerate(text.splitlines(), 1):
        words = line.split()
        if not words or words[0].startswith("#"):
            continue
        if len(words) < 2:
            raise ValueError(f"{source}:{n}: expected PATTERN PART...: {line}")
        pattern, parts = words[0], tuple(words[1:])
        bad = [p for p in parts if p not in valid]
        if bad:
            raise ValueError(f"{source}:{n}: unknown part(s) {', '.join(bad)}: {line}")
        if ("all" in parts or "none" in parts) and len(parts) != 1:
            raise ValueError(f"{source}:{n}: 'all' and 'none' must stand alone: {line}")
        rules.append((pattern, parts))
    return rules


def select_parts(rules, paths):
    chosen = set()
    for path in paths:
        matched = next((parts for pattern, parts in rules if fnmatch.fnmatchcase(path, pattern)), ("all",))
        if matched == ("all",):
            return ["all"]
        if matched == ("none",):
            continue
        chosen.update(matched)
    if not chosen:
        return []
    if len(chosen) == len(ALL_PARTS):
        return ["all"]
    return [p for p in ALL_PARTS if p in chosen]


def load_rules(root, table=None, git_ref=None):
    if git_ref is not None:
        text = subprocess.check_output(["git", "-C", str(root), "show", f"{git_ref}:{PARTS_REL}"], text=True)
        return parse_table(text, f"{git_ref}:{PARTS_REL}")
    path = Path(table) if table else root / PARTS_REL
    return parse_table(path.read_text(), str(path))


def diff_paths(root, a, b):
    raw = subprocess.check_output(
        ["git", "-C", str(root), "diff", "--name-only", "--no-renames", "-z", a, b],
        text=True,
        errors="replace",
    )
    return [p for p in raw.split("\0") if p]


def pk_sources(root):
    """The source files of every crate of the workspace that crates/pk is built from, pk's own included, repository-relative."""
    import tomllib

    snowglob = root / "snowglob"
    ws = tomllib.loads((snowglob / "Cargo.toml").read_text()).get("workspace", {}).get("dependencies", {})
    path_of = {d: (snowglob / v["path"]).resolve() for d, v in ws.items() if isinstance(v, dict) and "path" in v}
    seen, todo = set(), [(snowglob / "crates/pk").resolve()]
    while todo:
        c = todo.pop()
        if c in seen or not (c / "Cargo.toml").exists():
            continue
        seen.add(c)
        m = tomllib.loads((c / "Cargo.toml").read_text())
        tables = [m.get("dependencies", {}), m.get("build-dependencies", {})] + [t.get("dependencies", {}) for t in m.get("target", {}).values()]
        for t in tables:
            for d, v in t.items():
                if isinstance(v, dict) and v.get("workspace") and d in path_of:
                    todo.append(path_of[d])
                elif isinstance(v, dict) and "path" in v:
                    todo.append((c / v["path"]).resolve())
    return sorted(str(f.relative_to(root)) for c in seen for f in (c / "src").rglob("*.rs"))


def self_test(root):
    rules = load_rules(root)
    cases = [
        (["somewhere/new.rs"], ["all"]),
        (["snowglob/crates/crystal/src/ptrace.rs"], ["evil", "own", "trace"]),
        (["snowglob/crates/crystal/src/mcast.rs"], ["sockets"]),
        (["snowglob/crates/crystal/src/mcast.rs", "snowglob/crates/crystal/src/caps.rs"], ["caps", "own", "spaces", "sockets"]),
        (["snowglob/crates/flurry/src/trace.rs"], ["model"]),
        (["snowglob/crates/storage/src/tree.rs"], []),
        (["snowglob/crates/base-sched/src/lib.rs", "snowglob/crates/base-edge/src/lib.rs"], []),
        (["snowglob/crates/base-server/src/front.rs"], []),
        (["snowglob/crates/net/src/walls.rs"], []),
        (["snowglob/crates/mold/src/tar.rs"], ["all"]),
        (["snowglob/docs/foo.md"], []),
        (["snowglob/crates/flake/src/arena.rs"], ["all"]),
        (["snowglob/tests/native/parts.txt"], ["all"]),
        ([".github/workflows/ci.yml"], ["all"]),
        (["snowglob/verify/pages/trace.py"], ["model"]),
        (["snowglob/verify/book/README.md"], ["book"]),
        (["snowglob/crates/pk/src/bench.rs"], []),
        ([], []),
    ]
    for paths, want in cases:
        got = select_parts(rules, paths)
        assert got == want, f"select_parts({paths}) = {got}, want {want}"

    # pk is what test.sh runs: a file of any crate it is built from can break what the parts attack, so none of them may run no part
    # (a review: snowglob-mold, which pk links, was `none`).
    # pk's own subcommands are the table's to name one by one: bench and prof are none, as test.sh starts neither.
    for f in (f for f in pk_sources(root) if not f.startswith("snowglob/crates/pk/")):
        got = select_parts(rules, [f])
        assert got, f"{f}: pk is built from it, but it runs no part"

    # A line that names no file of the tree says nothing, and the files it meant fall to `all` or to a wider line without a word:
    # that happened when the split renamed kernel, cpu and store (linux, engine, storage).
    if (root / ".git").exists():
        files = subprocess.check_output(["git", "-C", str(root), "ls-files"], text=True).split()
        for pattern, _ in rules:
            assert any(fnmatch.fnmatchcase(f, pattern) for f in files), f"{pattern}: names no file of the tree"

    # Invalid part name must raise ValueError.
    for bad_table in ["snowglob/foo/* bogus\n", "snowglob/foo/* all snap\n", "snowglob/foo/* none evil\n", "onlyone\n"]:
        try:
            parse_table(bad_table, "synthetic")
        except ValueError:
            pass
        else:
            raise AssertionError(f"expected ValueError for {bad_table!r}")

    # Agreement with queue.py's Parts class (when present).
    queue_path = root / "snowglob/scripts/queue.py"
    spec = importlib.util.spec_from_file_location("queue_mod", queue_path)
    queue_mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(queue_mod)
    if hasattr(queue_mod, "Parts"):
        qp = queue_mod.Parts.__new__(queue_mod.Parts)
        qp.rules = rules
        for paths, want in cases:
            got = qp.select(paths)
            assert got == want, f"queue.Parts.select({paths}) = {got}, want {want}"
        assert queue_mod.ALL_PARTS == ALL_PARTS, "ALL_PARTS mismatch with queue.py"

    print("parts.py self-test: ALL PASSED")
    return 0


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    g_tbl = p.add_mutually_exclusive_group()
    g_tbl.add_argument("--table", help="path to parts.txt")
    g_tbl.add_argument("--git-ref", help="read snowglob/tests/native/parts.txt from this git ref")
    p.add_argument("--diff", nargs=2, metavar=("A", "B"), help="read changed paths from git diff A B")
    p.add_argument("--stdin", action="store_true", help="read changed paths from stdin, one per line")
    p.add_argument("--self-test", action="store_true")
    p.add_argument("paths", nargs="*")
    o = p.parse_args()

    root = repo_root()
    if o.self_test:
        return self_test(root)

    if o.diff:
        paths = diff_paths(root, o.diff[0], o.diff[1])
    elif o.stdin:
        paths = [line.strip() for line in sys.stdin if line.strip()]
    else:
        paths = o.paths

    rules = load_rules(root, table=o.table, git_ref=o.git_ref)
    selected = select_parts(rules, paths)
    if selected:
        print(" ".join(selected))
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, subprocess.CalledProcessError) as e:
        print(f"parts.py: {e}", file=sys.stderr)
        sys.exit(2)
