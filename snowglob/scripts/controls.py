#!/usr/bin/env python3
"""controls.py: every control that only the step `controls` runs is named there, and every name there is a test.

A control that needs the feature hostile is ignored in other builds and says so:

    #[cfg_attr(not(feature = "hostile"), ignore = "...: check.sh, step controls")]

Only check.sh's controls() runs it, and only by name: `cargo test` with names runs those, and a control that no line names
is never run, and fails nothing. So each such test must be named in controls(), in a `cargo test` of its own crate
(-p snowglob-<crate>) and of its own target (--lib for src/, --test <name> for tests/), at its path as cargo prints it
(module::tests::name): with --exact, the whole path; without, a part of it. The other way round, each name in a line with
--exact must be a test of that crate and target: a name that is wrong or was renamed runs nothing, and that passes too.

The controls of crates/base-server/tests/real.rs are found by controls() itself (a grep for their #[ignore], with the fn on
the next line); for them only that form is checked. Any other mention of "step controls" in an attribute is an error: the
lint can't tell what it marks.

CI runs the controls in parts by crate: the matrix of the job `controls` in .github/workflows/ci.yml, whose crates
packaging/public-ci/crates.sh says. So each control runs there exactly once only if its `cargo test` is for the crate that guards it
(`! has X || cargo test ... -p snowglob-X`, or after `has X || return`) and that crate is in exactly one part. Both are checked.

    controls.py            the tree as it is; exit 1 with what is missing
    controls.py --plant    the same on copies with a fault planted in each: a name left out, a name misspelt, a test
                           moved to another crate's line, a part of CI left out or doubled, a guard missing or wrong; each must be found
"""
import os
import re
import subprocess
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
CHECK = os.path.join(ROOT, "scripts/check.sh")
CI = os.path.normpath(os.path.join(ROOT, "../.github/workflows/ci.yml"))
CRATES_SH = os.path.join(ROOT, "packaging/public-ci/crates.sh")
REAL = "crates/base-server/tests/real.rs"
REAL_MARK = '#[ignore = "needs the feature hostile and SNOWGLOB_REAL_DATA'
MARK = re.compile(r'^\s*#\[cfg_attr\(not\(feature = "hostile"\), ignore = "[^"]*: check\.sh, step controls"\)\]\s*$')
FN = re.compile(r"^\s*(?:pub(?:\([a-z]+\))? )?(?:async )?fn ([a-z0-9_]+)\s*[<(]")
MOD = re.compile(r"^(\s*)(?:pub(?:\([a-z]+\))? )?mod ([a-z0-9_]+) \{\s*$")
VALUED = {"-p", "--package", "--test", "--features", "--target-dir", "-j", "--jobs", "--target", "--example", "--bin"}


def controls_body(text):
    """The lines of controls() in check.sh, its continuation lines joined: one string for each command."""
    m = re.search(r"^controls\(\) \{\n(.*?)^\}\n", text, re.M | re.S)
    if not m:
        return None
    return [c for c in m.group(1).replace("\\\n", " ").split("\n") if c.strip()]


def commands(body):
    """(crate, targets, exact, names) of each `cargo test` in controls(); targets is {"lib"} or the names of --test."""
    out = []
    for line in body:
        if "cargo test" not in line:
            continue
        toks = line[line.index("cargo test") + len("cargo test"):].split()
        crate, targets, names, i = None, set(), [], 0
        while i < len(toks):
            t = toks[i].strip('"')
            if t in VALUED and i + 1 < len(toks):
                v = toks[i + 1].strip('"')
                if t in ("-p", "--package"):
                    crate = v
                elif t == "--test":
                    targets.add(v)
                i += 2
                continue
            if t == "--lib":
                targets.add("lib")
            elif t in ("||", "&&", ";"):
                break
            elif re.fullmatch(r"[a-z][a-z0-9_]*(::[a-z0-9_]+)*", t):
                names.append(t)
            i += 1
        out.append((crate, targets, "--exact" in toks, names))
    return out


def parts_of(ci_text):
    """{part: its crates} of the job `controls` in ci.yml, a list of pairs: a part named twice stands there twice."""
    job = re.search(r"^  controls:\n(.*?)(?=^  \S|\Z)", ci_text, re.M | re.S)
    m = job and re.search(r"^        part: \[([a-z, ]+)\]$", job.group(1), re.M)
    if not m:
        return []
    env = {k: v for k, v in os.environ.items() if k not in ("BASE", "HEAD")}  # without them: all crates of the part
    out = []
    for part in m.group(1).replace(",", " ").split():
        r = subprocess.run(["sh", CRATES_SH, part], env=env, capture_output=True, text=True)
        line = re.search(r"^crates=(.*)$", r.stdout, re.M)
        out.append((part, line.group(1).split(",") if r.returncode == 0 and line else []))
    return out


def once(body, parts):
    """What keeps a `cargo test` of controls() from running in exactly one part."""
    if not parts:
        return [".github/workflows/ci.yml: no `part: [...]` in the job controls: nothing says which controls run"]
    bad, after = [], None
    for line in body:
        if m := re.fullmatch(r"\s*has ([a-z0-9-]+) \|\| return \$rc\s*", line):
            after = m.group(1)
        if "cargo test" not in line:
            continue
        m = re.match(r"\s*! has ([a-z0-9-]+) \|\| cargo test ", line)
        guard = m.group(1) if m else after
        crate = (commands([line])[0][0] or "").removeprefix("snowglob-")
        if guard != crate:
            bad.append(f"scripts/check.sh: controls(): a `cargo test` of {crate} is guarded by `has {guard}`: it runs in a wrong part, or in each")
        mine = [p for p, crates in parts if crate in crates]
        if len(mine) != 1:
            bad.append(f"ci.yml: the controls of {crate} run in {len(mine)} parts ({', '.join(mine) or 'none'}) of the job controls, not in one")
    return list(dict.fromkeys(bad))


def tests_in(text, mods):
    """(name, path as cargo prints it, line, marks) of each #[test] fn of a file whose module path is mods; marks are the
    attribute lines above it. And the `mod x;` it declares: (x, the inline modules around it, #[path] or None)."""
    out, decl, stack, attrs = [], [], [], []
    for n, line in enumerate(text.split("\n"), 1):
        while stack and re.fullmatch(re.escape(stack[-1][0]) + r"\}\s*", line):
            stack.pop()
        if m := MOD.match(line):
            stack.append((m.group(1), m.group(2)))
            attrs = []
            continue
        if m := re.match(r"^\s*(?:pub(?:\([a-z]+\))? )?mod ([a-z0-9_]+);", line):
            at = next((re.search(r'path\s*=\s*"([^"]+)"', a).group(1) for a in attrs if re.search(r'#\[path\s*=', a)), None)
            decl.append((m.group(1), [x for _, x in stack], at))
            attrs = []
            continue
        s = line.strip()
        if s.startswith("#[") or s.startswith("//") or (attrs and not s):
            if s.startswith("#["):
                attrs.append(line)
            continue
        if m := FN.match(line):
            if any(re.match(r"\s*#\[(tokio::)?test\b", a) for a in attrs):
                out.append((m.group(1), "::".join(mods + [x for _, x in stack] + [m.group(1)]), n, attrs))
        attrs = []
    return out, decl


def scan(root_files):
    """{crate: [(target, name, path, file, line, marks)]} of every #[test] fn that a target reaches, found as rustc finds
    modules: from src/lib.rs (--lib) and each tests/<t>.rs (--test t), through `mod x;` and #[path]. And the marked tests
    in files that no target reaches."""
    files = {os.path.normpath(p): t for p, t in root_files.items() if p.endswith(".rs")}
    found, problems, reached = {}, [], set()
    roots = []
    for p in files:
        rel = os.path.relpath(p, ROOT).split(os.sep)
        if len(rel) == 4 and rel[0] == "crates" and rel[2:] == ["src", "lib.rs"]:
            roots.append((rel[1], "lib", p))
        elif len(rel) == 4 and rel[0] == "crates" and rel[2] == "tests" and rel[3].endswith(".rs"):
            roots.append((rel[1], rel[3][:-3], p))
    for crate, target, root in roots:
        todo, seen = [(root, [], True)], set()
        while todo:
            p, mods, is_root = todo.pop()
            if p in seen or p not in files:
                continue
            seen.add(p)
            reached.add(p)
            tests, decl = tests_in(files[p], mods)
            for name, path, line, attrs in tests:
                found.setdefault(crate, []).append((target, name, path, os.path.relpath(p, ROOT), line, attrs))
            here = os.path.dirname(p)
            stem = os.path.basename(p)[:-3]
            base = here if is_root or stem == "mod" else os.path.join(here, stem)
            for x, inline, at in decl:
                if at:
                    q = os.path.normpath(os.path.join(here if not inline else os.path.join(base, *inline), at))
                    todo.append((q, mods + inline + [x], False))
                else:
                    d = os.path.join(base, *inline)
                    for q in (os.path.join(d, x + ".rs"), os.path.join(d, x, "mod.rs")):
                        if q in files:
                            todo.append((q, mods + inline + [x], False))
                            break
    for p, t in files.items():
        if p not in reached and MARK.search(t):
            problems.append(f"{os.path.relpath(p, ROOT)}: a control in a file that no target of its crate reaches (src/lib.rs, tests/*.rs, by mod)")
    return found, problems


def lint(check_text, files, parts):
    body = controls_body(check_text)
    if body is None:
        return ["scripts/check.sh: no controls() { ... } in it"]
    cmds = commands(body)
    found, bad = scan(files)
    bad += once(body, parts)
    for path, text in files.items():
        if not path.endswith(".rs"):
            continue
        rel = os.path.relpath(path, ROOT)
        lines = text.split("\n")
        for n, line in enumerate(lines, 1):
            if "step controls" not in line or not line.lstrip().startswith("#["):
                continue
            if rel == REAL and line.startswith(REAL_MARK):
                nxt = lines[n] if n < len(lines) else ""
                if not re.match(r"fn [a-z0-9_]*\(", nxt):
                    bad.append(f"{rel}:{n}: controls() finds this control by the line after its #[ignore], and that isn't `fn name(`")
                continue
            if not MARK.match(line):
                bad.append(f"{rel}:{n}: an attribute names the step controls in a form this lint doesn't know: {line.strip()}")
    for crate, tests in sorted(found.items()):
        pkg = f"snowglob-{crate}"
        for target, name, path, rel, line, attrs in tests:
            if not any(MARK.match(a) for a in attrs):
                continue
            if target is None:
                continue  # said above: its target can't be found
            ok = any(c == pkg and target in tg and any(e == path if ex else e in path for e in names) for c, tg, ex, names in cmds)
            if not ok:
                where = "--lib" if target == "lib" else f"--test {target}"
                bad.append(f"{rel}:{line}: the control {path} is in no `cargo test -p {pkg} {where}` of controls() in scripts/check.sh: it never runs")
    for c, tg, ex, names in cmds:
        if not ex:
            continue
        mine = [(t, p) for t, _, p, *_ in found.get((c or "").removeprefix("snowglob-"), [])]
        for e in names:
            if not any(p == e and t in tg for t, p in mine):
                bad.append(f"scripts/check.sh: controls(): `{e}` (-p {c}, {', '.join(sorted(tg))}, --exact) is no test there: it runs nothing")
    return bad


def tree():
    files = {}
    for top in ("crates",):
        for d, _, fs in os.walk(os.path.join(ROOT, top)):
            if "/target" in d:
                continue
            for f in fs:
                if f.endswith(".rs"):
                    p = os.path.join(d, f)
                    with open(p, encoding="utf-8") as fh:
                        files[p] = fh.read()
    with open(CHECK, encoding="utf-8") as fh:
        check = fh.read()
    with open(CI, encoding="utf-8") as fh:
        return check, files, fh.read()


def main(argv):
    check, files, ci = tree()
    parts = parts_of(ci)
    bad = lint(check, files, parts)
    if argv == []:
        for b in bad:
            print(f"error: {b}")
        print("controls.py: every control is run by name, in one part of CI, and every name is a test" if not bad else f"controls.py: {len(bad)} problems")
        return 1 if bad else 0
    if argv != ["--plant"]:
        sys.exit(__doc__)
    if bad:
        print("controls.py --plant: NOT RUN: the tree itself has problems; run controls.py")
        return 1
    plants = [
        ("a control left out", "follow::tests::a_frame_kept_that_is_somebody_elses_now_is_noticed", ""),
        ("a control of tests/ left out", " a_hole_left_mapped_is_noticed", ""),
        ("a name misspelt", "walls::tests::a_lock_that_stops_at_version_3_is_noticed", "walls::tests::a_lock_that_stops_at_version_4_is_noticed"),
        ("a path without its module", "slab::bits::tests::with_the_low_cells_given_out_it_is_noticed", "bits::tests::with_the_low_cells_given_out_it_is_noticed"),
        ("a control on another crate's line", "front::tests::a_key_counted_for_another_tenant_is_noticed || rc=1",
         "|| rc=1\n    ! has mold || cargo test -p snowglob-mold --lib --exact front::tests::a_key_counted_for_another_tenant_is_noticed || rc=1"),
    ]
    wrong = 0
    for name, old, new in plants:
        if check.count(old) != 1:
            print(f"WRONG {name}: `{old.strip()}` is in check.sh {check.count(old)} times, not once; the plant needs a new place")
            wrong += 1
            continue
        got = lint(check.replace(old, new), files, parts)
        print(f"{'ok   ' if got else 'WRONG'} {name}: {got[0] if got else 'not found'}")
        wrong += not got
    # What runs a control in no part of CI, or in two. Each must be found as that, not as something else.
    line = "part: [" + ", ".join(p for p, _ in parts) + "]"
    guard = "! has dome || cargo test"
    for name, old, new, text, want in [
        ("a part of CI left out", line, line.replace(", rest", ""), ci, "run in 0 parts (none)"),
        ("a part of CI that holds another's crates", line, line.replace("]", ", all]"), ci, "run in 2 parts"),
        ("a part that crates.sh doesn't know", line, line.replace("rest", "remainder"), ci, "run in 0 parts (none)"),
        ("no parts at all", line, "", ci, "nothing says which controls run"),
        ("a control without a guard", guard, "cargo test", check, "a `cargo test` of dome is guarded by `has None`"),
        ("a control behind another crate's guard", guard, "! has net || cargo test", check, "a `cargo test` of dome is guarded by `has net`"),
    ]:
        planted = text.replace(old, new)
        got = [] if text.count(old) != 1 or planted == text else \
            lint(check, files, parts_of(planted)) if text is ci else lint(planted, files, parts)
        got = [b for b in got if want in b]
        print(f"{'ok   ' if got else 'WRONG'} {name}: {got[0] if got else 'not found'}")
        wrong += not got
    # A marked test whose mark is in a form the lint doesn't know.
    p = os.path.join(ROOT, "crates/flurry/src/follow.rs")
    t = files[p]
    planted = t.replace('ignore = "a control, in builds with the feature hostile: check.sh, step controls")]',
                        'ignore = "a control: check.sh, step controls" )]', 1)
    got = lint(check, {**files, p: planted}, parts) if planted != t else []
    print(f"{'ok   ' if got else 'WRONG'} a mark in another form: {got[0] if got else 'not found'}")
    wrong += not got
    # A control of real.rs whose fn isn't on the line after its #[ignore]: controls() wouldn't find it.
    p = os.path.join(ROOT, REAL)
    t = files[p]
    i = t.find(REAL_MARK)
    j = t.find("\n", i) + 1
    planted = t[:j] + "#[allow(dead_code)]\n" + t[j:] if i >= 0 else t
    got = lint(check, {**files, p: planted}, parts) if planted != t else []
    print(f"{'ok   ' if got else 'WRONG'} a control of real.rs that controls() can't find: {got[0] if got else 'not found'}")
    wrong += not got
    print("controls.py --plant: ALL FOUND" if not wrong else f"controls.py --plant: {wrong} NOT FOUND")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
