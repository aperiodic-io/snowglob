#!/usr/bin/env python3
"""Damaged bytes for everything that reads bytes from outside (crates/noise.rs).

  noise.py            the tests as `cargo test` runs them
  noise.py N [SEED]   N times as many rounds, with other damages: for a run over night
  noise.py --plant    the control: each fault below, put into a copy of the crates, must make the named test fail
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

SNOWGLOB = Path(__file__).resolve().parent.parent
TESTS = {
    "snowglob-net": ["damage_never_gives_two_answers", "damaged_questions_get_no_foreign_address"],
    "snowglob-mold": ["damage_is_an_error_or_another_archive", "damaged_users_and_descriptions_do_no_harm"],
    "snowglob-scene": ["damaged_rows_are_refused_or_read_inside", "a_damaged_step_is_no_step"],
    "snowglob-storage": ["damage_never_gives_another_machine", "a_damaged_log_is_a_beginning_or_an_error"],
}
FAULTS = [
    # name, file, code, what stands there instead, test that must notice
    ("a name taken before the whole hello is there", "net/src/hello.rs", "if hs.len() >= 4 + len {\n", "if hs.len() + 1 >= 4 + len {\n", 0),
    ("a list of names longer than its extension", "net/src/hello.rs", "self.0.split_at_checked(n).ok_or(BadHello::NotTls)?", "self.0.split_at(n)", 0),
    ("the address of the name asked for before", "net/src/dns.rs", "            Some(i) => i,\n", "            Some(i) => i.saturating_sub(1),\n", 1),
    ("a label that ends behind the packet", "net/src/dns.rs", "let l = q.get(at..at + n)?;", "let l = &q[at..at + n];", 1),
    ("content cut short without a word", "mold/src/tar.rs", "        if n == 0 {\n            return Err(bad(\"archive is truncated\"));\n        }\n        self.left", "        self.left", 0),
    ("a header that must come in one piece", "mold/src/tar.rs", "            at += n;\n        }\n        if h.iter()", "            at += n;\n            break;\n        }\n        if h.iter()", 0),
    ("a record of a header longer than what is left", "mold/src/tar.rs", "len < sp + 3 || len > d.len() ||", "len < sp + 3 ||", 0),
    ("a user number that means: as it is", "mold/src/config.rs", ".filter(|&n| n != u32::MAX)", "", 1),
    ("a value longer than the row", "scene/src/pg.rs", "let v = b.get(..n)?;", "let v = &b[..n];", 0),
    ("sums of lengths that nobody checked", "scene/src/store.rs", "pages.checked_mul(8)?.checked_add(h.state_len as u64)?.checked_add(44 + len)?", "44 + len + pages * 8 + h.state_len as u64", 1),
    ("a step whose checksum is not looked at", "scene/src/store.rs", "if sum[..] != fixed[12..44] {", "if false {", 1),
    ("the state before the damage", "storage/src/image.rs", "meta.filter(|_| end == b.len())", "meta", 0),
    ("a record of the log at another place", "storage/src/wal.rs", "(crc32c(crc32c(0, &pos.to_le_bytes()), body) == crc).then_some(body)", "Some(body)", 1),
]


def run(root, crate, tests, env=None):
    e = {**os.environ, **(env or {})}
    e.setdefault("CARGO_TARGET_DIR", str(SNOWGLOB / "target"))
    p = subprocess.run(["cargo", "test", "-q", "--locked", "-p", crate, "--lib", "--", *tests], cwd=root, env=e, capture_output=True, text=True)
    n = sum(map(int, re.findall(r"(\d+) passed", p.stdout)))
    failed = re.findall(r"^    (\S+::\S+)$", p.stdout, re.M)
    return n, sorted(set(failed)), p.stdout + p.stderr


def plant():
    bad = 0
    with tempfile.TemporaryDirectory(prefix="noise.") as d:
        root = Path(d) / "snowglob"
        shutil.copytree(SNOWGLOB, root, ignore=shutil.ignore_patterns("target", ".git", "node_modules"), symlinks=True)
        for name, file, old, new, i in FAULTS:
            crate = "snowglob-" + file.split("/")[0]
            f = root / "crates" / file
            text = f.read_text()
            if text.count(old) != 1:
                print(f"WRONG  {name}: the code to change is there {text.count(old)} times")
                bad += 1
                continue
            f.write_text(text.replace(old, new))
            test = TESTS[crate][i]
            _, failed, out = run(root, crate, [test])
            f.write_text(text)
            ok = len(failed) == 1 and failed[0].endswith(test)
            print(f"{'ok   ' if ok else 'WRONG'}  {name}" + ("" if ok else "\n" + out[-1500:]), flush=True)
            bad += not ok
    return bad


def main():
    a = sys.argv[1:]
    if a == ["--plant"]:
        return plant() > 0
    env = {"SNOWGLOB_NOISE": str(int(a[0])), "SNOWGLOB_NOISE_SEED": str(int(a[1]) if len(a) > 1 else 1)} if a else {}
    bad = 0
    for crate, tests in TESTS.items():
        n, failed, out = run(SNOWGLOB, crate, tests, env)
        ok = n == len(tests) and not failed
        print(f"{'ok   ' if ok else 'WRONG'}  {crate}: {n} of {len(tests)}" + ("" if ok else "\n" + out[-3000:]), flush=True)
        bad += not ok
    return bad > 0


sys.exit(main())
