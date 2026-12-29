#!/usr/bin/env python3
"""What kani.py's cache must not hand back: an "ok" for a proof whose inputs changed. A second reviewer (5191cbb5) found
that the key missed the specifications that two crates include from verify/, so a changed specification counted as proven.

  kani-test.py [KANI_PY]   the key of each crate with proofs, before and after each change below, in a copy of the tree

Each change must give another key; the controls must not (a file that no crate reads) and must (a file of the crate). With the kani.py
of before the repair as KANI_PY the first cases fail: that is this test's control.
"""
import os
import shutil
import sys
import tempfile
import types
from pathlib import Path

SNOWGLOB = Path(__file__).resolve().parent.parent.parent


def load(path):
    k = types.ModuleType("kani")
    k.__file__ = str(path)
    exec(compile(path.read_text().replace("sys.exit(main())", ""), str(path), "exec"), k.__dict__)
    return k


def main():
    bad = 0
    with tempfile.TemporaryDirectory(prefix="kani-key.") as d:
        root = Path(d) / "snowglob"
        root.mkdir()
        for f in ("Cargo.toml", "Cargo.lock"):
            shutil.copy(SNOWGLOB / f, root)
        for x in ("crates", "verify", "docs"):
            shutil.copytree(SNOWGLOB / x, root / x, symlinks=True, ignore=shutil.ignore_patterns("target"))
        kani_py = root / "verify/edges/kani.py"
        if len(sys.argv) > 1:
            shutil.copy(sys.argv[1], kani_py)

        def keys():
            k = load(kani_py)
            return {c: k.cache_key("prove", "v", c, "h", root, k.crate_closure(root, c)) for c in k.CRATES}

        def case(what, crate, change, differ):
            nonlocal bad
            before = keys()
            undo = change()
            after = keys()
            undo()
            same = before[crate] == after[crate]
            ok = same != differ
            bad += not ok
            print(f"{'ok   ' if ok else 'WRONG'} {what}: {crate} {'another key' if not same else 'the same key'}", flush=True)

        def edit(rel):
            def change():
                p = root / rel
                old = p.read_bytes()
                p.write_bytes(old + (b"\n# changed\n" if rel.endswith(".py") else b"\n// changed\n"))
                return lambda: p.write_bytes(old)

            return change

        def env(name, value):
            def change():
                old = os.environ.get(name)
                os.environ[name] = value
                return lambda: os.environ.pop(name) if old is None else os.environ.__setitem__(name, old)

            return change

        # What rustc reads from outside the crate's folder.
        case("a specification that place.rs includes", "snowglob-flurry", edit("verify/place/spec.rs"), True)
        case("a specification that pagestate.rs includes", "snowglob-flurry", edit("verify/pagestate/spec.rs"), True)
        case("a module that net names by #[path]", "snowglob-net", edit("crates/noise.rs"), True)
        # What decides the build or the verdict besides the files.
        case("RUSTFLAGS", "snowglob-seal", env("RUSTFLAGS", "--cfg changed"), True)
        case("how kani.py judges", "snowglob-seal", edit("verify/edges/kani.py"), True)
        # The controls: a file of the crate changes the key, one that no crate reads doesn't.
        case("control, a file of the crate", "snowglob-flurry", edit("crates/flurry/src/place.rs"), True)
        case("control, a file that no crate reads", "snowglob-flurry", edit("verify/filters/README.md"), False)
    print("ALL AS EXPECTED" if not bad else f"{bad} WRONG")
    return bad != 0


sys.exit(main())
