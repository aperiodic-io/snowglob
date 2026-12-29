#!/usr/bin/env python3
"""What proven.py must not hand back: an answer of a prover for a proof whose inputs changed, or one that wasn't as expected. No prover is
needed: stand-ins for Verus and TLC count how often they are asked, in a copy of the tree. edges/kani-test.py does the same for Kani.

A change of what a proof reads must ask the prover again. The controls: a file that no proof reads must not, and with a key that forgets the
files a changed specification counts as proven."""
import os
import shutil
import sys
import tempfile
import types
from pathlib import Path

HERE = Path(__file__).resolve().parent
bad = 0


def say(ok, what):
    global bad
    bad += not ok
    print(f"{'ok   ' if ok else 'WRONG'} {what}", flush=True)


def load(path, name):
    m = types.ModuleType(name)
    m.__file__ = str(path)
    sys.modules.pop("proven", None)
    exec(compile(path.read_text(), str(path), "exec"), m.__dict__)
    return m


def verus(root):
    h = load(root / "verify/heart.py", "heart")
    asked, answer, tool = [], {}, ["verus 1"]
    h.verus = lambda: tool[0]
    right = lambda code, out: code == 0

    def run(top, name):
        asked.append(name)
        # Everything that the key names is there, and nothing else is.
        answer["files"] = sorted(str(f.relative_to(top)) for f in top.rglob("*") if f.is_file())
        return answer.get("code", 0), "said"

    h.run = run

    def again(name="place"):
        n = len(asked)
        code = h.prove(root, name, right)[0]
        return len(asked) > n, code

    say(again()[0] and not again()[0], "Verus: the same proof is run once")
    say("crates/flurry/src/place.rs" in answer["files"] and "verify/place/spec.rs" in answer["files"] and "crates/flurry/src/pagestate.rs" not in answer["files"],
        "Verus: the proof gets the files of its key and no others")
    for rel, want in [("verify/place/spec.rs", True), ("crates/flurry/src/place.rs", True), ("verify/place/root.rs", True), ("crates/seal/src/place.rs", True),
                      ("crates/dome/stub/abi.h", True), ("verify/README.md", False), ("crates/flurry/src/lib.rs", False)]:
        f = root / rel
        old = f.read_bytes()
        f.write_bytes(old + b"\n// changed\n")
        say(again()[0] == want, f"Verus: {'again' if want else 'control, not again'} after a change of {rel}")
        f.write_bytes(old)
    say(not again()[0], "Verus: as before, with the old files back")
    tool[0] = "verus 2"
    say(again()[0], "Verus: again with another prover")
    answer["code"] = 1
    spec = root / "verify/place/spec.rs"
    spec.write_bytes(spec.read_bytes() + b"\n// wrong\n")
    say(again() == (True, 1) and again() == (True, 1), "Verus: a proof that failed is run each time")
    # A kept answer that isn't as expected (another number of functions is wanted now, say) isn't handed back.
    answer["code"] = 0
    again()
    say(h.prove(root, "place", lambda code, out: out == "something else")[2] == "", "Verus: a kept answer that isn't as expected is asked for again")
    for f in h.proven.DIR.glob("*.json"):
        f.write_text("{")
    say(again()[0], "Verus: again if what was kept is damaged")
    h.proven.ANEW = True
    say(again()[0], "Verus: again with --no-cache")
    h.proven.ANEW = False
    whole = h.proven.key
    h.proven.key = lambda files, **what: whole({}, **what)
    again()
    spec.write_bytes(spec.read_bytes() + b"\n// changed\n")
    say(not again()[0], "Verus: control, with a key that forgets the files a changed specification counts as proven")


def tlc(root):
    r = load(root / "verify/pages/run.py", "pages")
    asked, found, tool = [], [""], ["tlc 1"]
    r.prover = lambda: tool[0]
    r.inspect = types.SimpleNamespace(getsource=lambda f: "how")
    r.tlc = lambda sizes, inv, limit, show=False: (asked.append(sizes), (found[0], "facts"))[1]

    def again(sizes=r.ALONE, inv="Right", want=""):
        n = len(asked)
        got = r.search(sizes, inv, 1, lambda f: f == want)[0]
        return len(asked) > n, got

    say(again()[0] and not again()[0], "TLC: the same search is run once")
    say(again(r.TWO)[0] and again(inv="Alone")[0], "TLC: again with other sizes, and for another invariant")
    f = root / "verify/pages/Pages.tla"
    f.write_bytes(f.read_bytes() + b"\n")
    say(again()[0], "TLC: again after a change of the model")
    tool[0] = "tlc 2"
    say(again()[0], "TLC: again with another TLC")
    for what, answer in (("found something", "Right"), ("didn't end", None)):
        found[0] = answer
        f.write_bytes(f.read_bytes() + b"\n")
        say(again() == (True, answer) and again() == (True, answer), f"TLC: a search that {what} is run each time")
    # Every search of the whole run goes through what is kept, the planted faults and the situations, too.
    r.shutil = types.SimpleNamespace(which=lambda _: "java")
    (root / "tools/tlc/classes/tlc2").mkdir(parents=True)
    (root / "tools/tlc/classes/tlc2/TLC.class").write_text("")
    r.TOOLS = root / "tools"
    r.tlc = lambda sizes, inv, limit, show=False: (asked.append(sizes), (
        next((i.split()[0] for n, _, s, i in r.FAULTS if sizes == {"Faults": f'{{"{n}"}}'} | s), inv if inv.startswith("Never") else ""), "facts"))[1]
    r.print = lambda *a, **k: None
    argv, sys.argv = sys.argv, ["run.py"]
    first, a = r.main(), len(asked)
    second, b = r.main(), len(asked)
    sys.argv = argv
    say(not first and not second and a > len(r.FAULTS) + len(r.REACH) and a == b, "TLC: a whole run after a whole run asks for nothing")


with tempfile.TemporaryDirectory(prefix="proven-test.") as d:
    root = Path(d) / "snowglob"
    for x in ("crates", "verify"):
        shutil.copytree(HERE.parent / x, root / x, symlinks=True, ignore=shutil.ignore_patterns("target", "__pycache__"))
    os.environ["SNOWGLOB_PROOF_CACHE"] = d + "/kept"
    os.environ.pop("SNOWGLOB_PROOFS_ANEW", None)
    verus(root)
    tlc(root)
print("ALL AS EXPECTED" if not bad else f"{bad} WRONG")
sys.exit(bad != 0)
