#!/usr/bin/env python3
"""Whatever a proof takes for granted must stand in ASSUMPTIONS.md: file, function or type, what, how often, and why.
One that is new, gone, or there more often is an error.

  cheats.py          check
  cheats.py --new    print the lines that ASSUMPTIONS.md lacks, to be filled in
  cheats.py --plant  the controls: each line below, put into a copy, must be noticed
"""
import re
import shutil
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
# What it is called in the table, and how it looks. Verus: body or item not looked at, statement without proof, value without
# definition. Kani: values left out, functions replaced.
KINDS = [
    ("not looked at", r"\bexternal(_body|_fn_specification|_type_specification|_trait_specification)?\b(?!\s*=)|\bassume_specification\b|\bexec_allows_no_decreases_clause\b"),
    ("claimed", r"(?<!::)\bassume\s*\(|\badmit\s*\(|\bbroadcast\s+axiom\b|\baxiom\s+fn\b|\baxiom\s*\("),
    ("not defined", r"\buninterp\b"),
    ("values left out", r"\bkani::assume\s*\("),
    ("replaced", r"\bkani::stub(_verified)?\b"),
]
ITEM = re.compile(r"\b(fn|struct|enum|impl|mod|macro_rules!)\s+(\w+)")


def code_of(line):
    # Text and comments don't count.
    return re.sub(r'"(\\.|[^"\\])*"', '""', re.sub(r"(^|\s)//.*", "", line))


def find(root):
    found = Counter()
    files = [f for d in ("crates", "verify") for f in sorted((root / d).rglob("*.rs"))]
    for f in files:
        text = f.read_text(errors="replace")
        lines = [code_of(x) for x in text.split("\n")]
        # The words of Verus mean something else where it isn't used: `admit` lets a request in.
        kinds = [k for k in KINDS if "kani" in k[1] or "verus" in text]
        for n, line in enumerate(lines):
            for kind, p in kinds:
                for m in re.finditer(p, line):
                    # Of an attribute, the item it stands before; otherwise the function it stands in.
                    attribute = re.match(r"\s*(#!?\[|pub |uninterp|broadcast|axiom)", line)
                    where = [line[m.start():], *lines[n + 1:]] if attribute else reversed([*lines[:n], line[:m.start()]])
                    item = next((i[2] for x in where for i in [ITEM.search(x)] if i), "?")
                    found[str(f.relative_to(root)), item, kind] += 1
    return found


def table():
    out = Counter()
    for n, line in enumerate((HERE / "ASSUMPTIONS.md").read_text().split("\n"), 1):
        c = [x.strip() for x in line.strip().strip("|").split("|")]
        if not line.startswith("| `") or len(c) != 5:
            continue
        key = c[0].strip("`"), c[1].strip("`"), c[2]
        if key in out or not c[3].isdigit() or len(c[4]) < 10:
            sys.exit(f"ASSUMPTIONS.md:{n}: twice, or without a number or a reason")
        out[key] = int(c[3])
    return out


PLANT = [
    ("a function that isn't looked at", "crates/flurry/src/place.rs", "\n#[cfg_attr(verus_keep_ghost, verus_verify(external_body))]\nfn more() {}\n"),
    ("a claim in a proof", "verify/place/spec.rs", "\nverus! { proof fn more() { assume(false); } }\n"),
    ("the same without a word for it", "verify/place/spec.rs", "\nverus! { proof fn more() { admit(); } }\n"),
    ("values left out", "crates/net/src/proto.rs", "\nfn more() {\n    kani::assume(false);\n}\n"),
    ("a file of its own", "crates/crystal/src/more.rs", "verus! { broadcast axiom fn more() ensures false; }\n"),
]


def plant():
    bad = 0
    with tempfile.TemporaryDirectory(prefix="cheats.") as d:
        for x in ("crates", "verify"):
            shutil.copytree(HERE.parent / x, Path(d) / x, symlinks=True)
        for name, file, more in PLANT:
            f = Path(d) / file
            was = f.read_text() if f.exists() else None
            f.write_text((was or "") + more)
            r = subprocess.run([sys.executable, "-I", __file__, d], capture_output=True, text=True)
            f.unlink() if was is None else f.write_text(was)
            ok = r.returncode == 1 and "more" in r.stdout and r.stdout.count("cheats:") == 1
            bad += not ok
            print(f"{'ok   ' if ok else 'WRONG'} {name}: {r.stdout.strip() or r.stderr.strip()}")
    return bad > 0


def main():
    a = sys.argv[1:]
    if a == ["--plant"]:
        return plant()
    found, listed = find(Path(a[0]) if a and a[0] != "--new" else HERE.parent), table()
    if a == ["--new"]:
        for k, n in found.items():
            if listed[k] != n:
                print(f"| `{k[0]}` | `{k[1]}` | {k[2]} | {n} | |")
        return 0
    bad = [k for k in {**found, **listed} if found[k] != listed[k]]
    for k in bad:
        print(f"cheats: {k[0]}: {k[1]}: {k[2]}: {found[k]} times here, {listed[k]} in ASSUMPTIONS.md")
    if not bad:
        print(f"cheats: {sum(found.values())} assumptions, all listed")
    return bool(bad)


sys.exit(main())
