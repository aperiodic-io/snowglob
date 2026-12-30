#!/usr/bin/env python3
"""Faults planted in a copy of crates/storage/src/tree.rs, about the notes in SUPER: the tests of the crate must notice each of them.

    python3 -I verify/edges/plant_tree.py [NUMBER...]       from snowglob/; CARGO_TARGET_DIR is respected

The decision itself (valid.rs) is proven, and its faults are in kani.py."""
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

SNOWGLOB = Path(__file__).resolve().parents[2]
POWER, TREE, LIB = ["--test", "power", "nothing_acknowledged"], ["--test", "tree"], ["--lib", "note_tests"]
# What is wrong, the text, what takes its place, the tests that must fail.
FAULTS = [
    ("SUPER speaks of a batch before it is there", "            let b = batch(g.nonce, pos, &recs);\n            drop(g);",
     "            let b = batch(g.nonce, pos, &recs);\n            self.notes.tell(Note { at: pos + b.len() as u64, ..g.note() });\n"
     "            std::thread::sleep(Duration::from_millis(20));\n            drop(g);", POWER),
    ("SUPER speaks for contents that are under way", "at: self.pos, mark: self.mark() }", "at: self.pos, mark: self.next }", POWER),
    ("SUPER names the old log again", "        if n.gen < last.gen {", "        if n.gen == u64::MAX {", LIB),
    ("both places are one", "&b, n.seq % 2 * PG as u64)", "&b, 0)", LIB),
    ("a log that is too short is taken", "if pos < pick.at && !accept_loss {", "if false && pos < pick.at {", TREE),
    ("contents that SUPER speaks for may be gone", "let (mut end, mut sure) = (u64::MAX, pick.mark);", "let (mut end, mut sure) = (u64::MAX, 0);", TREE),
    ("END is not written", "let _ = write(&self.end, \"end\", &end_note(&n), 0);", "", TREE),
    ("END is not read", "reached(&c, read_end(dir).filter(|e| e.mark <= HIGHEST), last.mark)", "reached(&c, None, last.mark)", TREE),
    ("END runs ahead of the disk", "            let b = batch(g.nonce, pos, &recs);\n            drop(g);",
     "            let b = batch(g.nonce, pos, &recs);\n            let n = Note { at: pos + b.len() as u64, ..g.note() };\n"
     "            let _ = write(&self.notes.end, \"end\", &end_note(&n), 0);\n            drop(g);", POWER),
    ("nothing is noted at the end", "            let _ = w.join();", "            let _ = w;\n            self.notes.want().end = false;", TREE),
]


def main():
    bad = 0
    with tempfile.TemporaryDirectory(prefix="plant.") as d:
        for f in ["Cargo.toml", "Cargo.lock"]:
            shutil.copy(SNOWGLOB / f, d)
        shutil.copytree(SNOWGLOB / "crates", Path(d) / "crates", symlinks=True)
        file = Path(d) / "crates/storage/src/tree.rs"
        good = file.read_text()
        env = {"CARGO_TARGET_DIR": str(SNOWGLOB / "target/plant"), **os.environ}
        for i, (name, old, new, tests) in enumerate(FAULTS):
            if sys.argv[1:] and str(i) not in sys.argv[1:]:
                continue
            assert good.count(old) == 1, f"{name}: the text is there {good.count(old)} times"
            file.write_text(good.replace(old, new))
            cmd = ["cargo", "test", "--release", "-p", "snowglob-storage", "--features", "tape", *tests]
            r = subprocess.run(cmd, cwd=d, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            failed = re.findall(r"^test (\S+) \.\.\. FAILED", r.stdout, re.M)
            # One that doesn't compile shows nothing.
            bad += not failed
            print(f"{'ok   ' if failed else 'WRONG'} {name}: {', '.join(failed) or r.stdout[-600:]}", flush=True)
    return bad


if __name__ == "__main__":
    sys.exit(1 if main() else 0)
