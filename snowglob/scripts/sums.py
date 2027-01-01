#!/usr/bin/env python3
"""No new sum that can wrap in the files that take numbers from a guest: a release build wraps silently, a debug build ends.

usage: sums.py [--update | --plant | --list FILE]

clippy's `arithmetic_side_effects`, but only in FILES, and by the text of the line, so that moved lines stay known. Lines in
scripts/sums-baseline were there before and were read: each number in them is one of ours, or is bounded in the lines above. A line that
is changed is a new one. Use `checked_add` (then the errno Linux gives), `saturating_` or `wrapping_`, which says that it is meant.
--update writes the list anew: only after reading what it adds. --plant is the control: a line with a sum that isn't on the list, in a
copy of the tree, must be found.
"""
import collections, json, os, shutil, subprocess, sys, tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASE = os.path.join(ROOT, "scripts/sums-baseline")
FILES = {f"crates/crystal/src/{f}.rs": "snowglob-crystal" for f in ("amd64", "kern", "io", "net", "net/inet", "net/udp", "net/unix", "pipe", "procfs")}
FILES |= {"crates/flurry/src/place.rs": "snowglob-flurry", "crates/net/src/dns.rs": "snowglob-net"}


def found(root):
    """How often each line of FILES has a sum that clippy can't prove right, and where."""
    out, target = collections.OrderedDict(), os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target"))
    for package in sorted(set(FILES.values())):
        # clippy says nothing again about what it has seen, unless its arguments are others: a target directory of its own, and touched.
        os.utime(os.path.join(root, next(f for f, p in FILES.items() if p == package).split("/src/")[0], "src/lib.rs"))
        cmd = ["cargo", "clippy", "--locked", "--release", "--message-format=json", "-p", package, "--lib", "--target-dir", os.path.join(target, "sums"),
               "--", "--cap-lints", "warn", "-A", "warnings", "--force-warn", "clippy::arithmetic_side_effects"]
        p = subprocess.run(cmd, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        if p.returncode:
            sys.exit(p.stderr[-3000:] or "cargo clippy failed")
        for line in p.stdout.splitlines():
            m = json.loads(line)
            if m.get("reason") != "compiler-message" or (m["message"]["code"] or {}).get("code") != "clippy::arithmetic_side_effects":
                continue
            s = next(s for s in m["message"]["spans"] if s["is_primary"])
            f = os.path.relpath(os.path.join(root, s["file_name"]), root)
            if f in FILES:
                # Each place once; the text of the first line is its name.
                out.setdefault((f, s["text"][0]["text"].strip()), set()).add((s["line_start"], s["column_start"]))
    return out


def known():
    c = collections.Counter()
    for l in open(BASE):
        if l.strip() and not l.startswith("#"):
            f, text = l.rstrip("\n").split(": ", 1)
            c[f, text] += 1
    return c


def new(root):
    base = known()
    return [(f, min(at)[0], text) for (f, text), at in found(root).items() if len(at) > base[f, text]]


if "--update" in sys.argv:
    with open(BASE, "w") as o:
        o.write("# sums.py: sums that were read, one line for each place\n")
        o.writelines(f"{f}: {text}\n" for (f, text), at in sorted(found(ROOT).items()) for _ in at)
elif "--list" in sys.argv:
    for (f, text), at in found(ROOT).items():
        if f == sys.argv[-1]:
            print(*sorted({a[0] for a in at}), text)
elif "--plant" in sys.argv:
    with tempfile.TemporaryDirectory() as d:
        for x in ("Cargo.toml", "Cargo.lock", "crates", "clippy.toml"):
            at = os.path.join(ROOT, x)
            if os.path.isdir(at):
                shutil.copytree(at, os.path.join(d, x), ignore=shutil.ignore_patterns("target"))
            elif os.path.exists(at):
                shutil.copy(at, os.path.join(d, x))
        for f in FILES:
            with open(os.path.join(d, f), "a") as o:
                o.write("\npub fn planted_end(start: u64, len: u64) -> u64 {\n    start + len\n}\n")
        got = [(f, t) for f, _, t in new(d)]
    if sorted(got) != sorted((f, "start + len") for f in FILES):
        sys.exit(f"the control: planted in {len(FILES)} files, found {got}")
    print(f"the control: a new sum is found in each of {len(FILES)} files")
else:
    bad = new(ROOT)
    for f, line, text in bad:
        print(f"{f}:{line}: a new sum that can wrap: {text}")
    if bad:
        sys.exit("see scripts/sums.py")
    print(f"{sum(known().values())} sums in {len(FILES)} files, all read before")
