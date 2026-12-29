#!/usr/bin/env python3
"""Every place where our code takes a number, a length or a message from a confined process or a helper, found in the code
and compared with places.txt, which says for each why no value does harm. A place that is new, or gone, or there more often
than listed, is an error: write down what makes it harmless, or a proof (README.md).

  places.py          check
  places.py --new    print the lines that places.txt lacks, to be filled in
  places.py --root D look at another copy of snowglob/
  places.py --plant  the controls: each new way in below, put into a copy, must be noticed
"""
import re
import shutil
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
CRATES = ["flurry", "crystal", "base-server", "net", "flake", "dome", "seal"]
# Crates that are not looked at, and why. One that stands in neither list is an error.
EXCUSED = {
    "agent": "runs inside of the guest; its words reach us as the guest's",
    "fs": "gets what the kernel hands it: no process, no socket and no shared memory of its own (checked below)",
    "lab": "experiments, not in the product",
    "mold": "reads images, not processes: damaged ones are its fuzzer's",
    "pk": "a tool for tests and measurements, on top of `engine` and `linux`",
    "base-edge": "reads clients over TCP (http.rs, door.rs), whose bytes are the API's to check; no process, no helper, no shared memory (checked below)",
    "glint": "writes lines of the log and takes nothing from anybody",
    "base-sched": "decides from what the server counted; it reads files of the host (/proc, control groups), no guest and no client",
    "storage": "files of our own; damaged ones are the storage tests'",
    "scene": "a tool that prepares machines",
}
# In an excused crate of the product none of these may appear.
WAYS_IN = re.compile(r"\blibc::(recv\w*|process_vm_readv|ptrace|socketpair|memfd_create)\b|\bMAP_SHARED\b|UnixStream|UnixDatagram|UnixListener")
QUIET = ["agent", "base-edge", "fs", "mold", "glint", "base-sched", "storage"]
DOORS = {
    # Words of the pages that the other side can write. `Pages` keeps its fields to itself: there is no other way.
    r"\.word\(": ["flurry"],
    r"\.ctl\.read\(|\.atomic\(": CRATES,
    r"\.ours\(": ["flurry"],
    r"read_volatile|read_unaligned": CRATES,
    r"cast::<(std::sync::atomic::)?AtomicU?(32|64)>": CRATES,
    # Memory of a guest: whole pieces can be used once; a word that others write to as well is looked at in place.
    r"\bPiece::new\(|\b(self|k|m)\.(words?|peek)\(|\.mm_update\(": ["flurry", "crystal"],
    # Messages.
    r"\blibc::(recv|recvmsg|recvfrom|read|pread|process_vm_readv|ptrace)\(": CRATES,
    r"\bfront::recv\(|(?<![.\w])recv\(|\brecv_fd\(": ["base-server"],
    r"\b(link|l|wake|launcher)\.read\w*\(|\.take::<": ["net", "base-server", "dome", "seal"],
    r"\bn\.(args|nr|ip|pid|id)\b": ["flurry"],
    r"\bmsg\[|\bhello\[": ["flurry"],
    # How a new way in would begin: memory for two, a pair of sockets, a descriptor out of nothing.
    r"\bMAP_SHARED\b|\bSYS_memfd|memfd_create\(|\bmemfd\(": ["flurry", "flake", "net", "base-server", "dome"],
    # How many bytes of extended state are copied to and from the pages: `frame` checked for one size, that of this host.
    r"\bfcsr = |\bRegs \{ ": ["flurry", "crystal", "base-server"],
    r"\bsocketpair\(|UnixStream::pair|UnixDatagram|\bpipe2?\(": ["flurry", "flake", "net", "base-server", "dome"],
}
PAGES = {"range", "has", "one", "word", "set", "read", "write", "len", "atomic", "ours"}
SKIP = re.compile(r'\s*#\[cfg\((test|kani|all\(test\b.*|feature = "hostile")\)\]')


def lines(text, name):
    """The lines of the product: without tests, proofs, what only the test build has, and comments."""
    skip, end = False, None
    for n, line in enumerate(text.split("\n"), 1):
        if end is not None:
            if line.startswith(end):
                end = None
            continue
        if skip:
            if line.lstrip().startswith(("#[", "//")):
                continue
            skip = False
            code = line.split("//")[0].rstrip()
            if code.endswith("{"):
                end = line[: len(line) - len(line.lstrip())] + "}"
            elif not code.endswith((";", "}", ",")):
                sys.exit(f"{name}:{n}: I do not see where this item ends: {line}")
            continue
        if SKIP.match(line):
            skip = True
            continue
        code = re.sub(r"(^|\s)//.*", "", line).strip()
        if code:
            yield n, re.sub(r"\s+", " ", code)
    if end is not None or skip:
        sys.exit(f"{name}: an item that is left out does not end")


def find(root):
    found, at = Counter(), {}
    for crate in CRATES:
        doors = [re.compile(p) for p, c in DOORS.items() if crate in c]
        src = root / "crates" / crate / "src"
        # A module that only the test build has, in a file of its own.
        tests = {f"{m}.rs" for m in re.findall(r"#\[cfg\(test\)\]\nmod (\w+);", (src / "lib.rs").read_text())} if (src / "lib.rs").exists() else set()
        for f in sorted(src.rglob("*.rs")):
            if f.name in tests:
                continue
            name = f"{crate}/{f.relative_to(root / 'crates' / crate / 'src')}"
            for n, code in lines(f.read_text(), name):
                if any(d.search(code) for d in doors):
                    found[name, code] += 1
                    at.setdefault((name, code), n)
    return found, at


def table():
    """`file | how often | what makes it harmless`, and under it the line of code."""
    out, why, head = Counter(), {}, None
    for n, line in enumerate((HERE / "places.txt").read_text().split("\n"), 1):
        if not line.strip() or line.startswith("#"):
            continue
        if line.startswith("    "):
            if not head:
                sys.exit(f"places.txt:{n}: code without a head")
            key = head[0], line.strip()
            if key in out:
                sys.exit(f"places.txt:{n}: twice: {line.strip()}")
            out[key], why[key] = head[1], head[2]
        else:
            p = [x.strip() for x in line.split("|")]
            if len(p) != 3 or not p[1].isdigit() or not p[2]:
                sys.exit(f"places.txt:{n}: not `file | how often | reason`")
            head = p[0], int(p[1]), p[2]
    return out, why


PLANTED = [
    ("another word of a lane", "flurry/src/native.rs", "\nimpl Lane {\n    fn more(&self) -> u64 {\n        self.word(48)\n    }\n}\n"),
    ("the same word once more", "flurry/src/native.rs", "\nimpl Lane {\n    fn more(&self) {\n        l.tid = l.word(88) as i32;\n    }\n}\n"),
    ("another door of `Pages`", "flurry/src/place.rs", None),
    ("another socket", "base-server/src/hub.rs", "\nfn more() {\n    let (a, b) = UnixStream::pair().unwrap();\n}\n"),
    ("registers of another size", "flurry/src/smp.rs", "\nfn more(r: &mut Regs, n: u64) {\n    r.fcsr = n;\n}\n"),
    ("a socket in a crate that is excused", "storage/src/lib.rs", "\nfn more() {\n    let a = std::os::unix::net::UnixStream::pair();\n}\n"),
    ("a word of a guest looked at in place", "crystal/src/net.rs", "\nimpl K<'_> {\n    fn more(&mut self) -> Res {\n        Ok(self.word(8, Access::Read)?.load(SeqCst) as u64)\n    }\n}\n"),
    ("a piece of memory from elsewhere", "flurry/src/guest.rs", "\nfn more(p: *mut u8) -> Piece {\n    unsafe { Piece::new(p, 0, 4096) }\n}\n"),
    ("a new crate", "more/src/lib.rs", "fn more() {}\n"),
    ("a place behind the tests", "net/src/proto.rs", "\nfn more(f: &mut Frames) {\n    let _ = f.take::<ToBroker>();\n}\n"),
]


def plant():
    bad = 0
    with tempfile.TemporaryDirectory(prefix="places.") as d:
        shutil.copytree(HERE.parent.parent / "crates", Path(d) / "crates", symlinks=True)
        for name, file, more in PLANTED:
            f = Path(d) / "crates" / file
            new = not f.exists()
            if new:
                f.parent.mkdir(parents=True)
            whole = "" if new else f.read_text()
            f.write_text(whole + more if more else whole.replace("\nimpl Pages {\n", "\nimpl Pages {\n    pub fn more(&self) -> *mut u8 {\n        self.at\n    }\n", 1))
            r = subprocess.run([sys.executable, "-I", __file__, "--root", d], capture_output=True, text=True)
            f.write_text(whole)
            if new:
                shutil.rmtree(f.parent.parent)
            ok = r.returncode == 1 and r.stdout.count("places:") == 1
            bad += not ok
            print(f"{'ok   ' if ok else 'WRONG'} {name}: {r.stdout.strip() or r.stderr.strip()}")
    return bad > 0


def main():
    a = sys.argv[1:]
    if "--plant" in a:
        return plant()
    root = Path(a[a.index("--root") + 1]) if "--root" in a else HERE.parent.parent
    found, at = find(root)
    listed, why = table()
    if "--new" in a:
        for (f, c), k in found.items():
            if listed[f, c] != k:
                print(f"{f} | {k} | \n    {c}")
        return 0
    bad = 0
    for (f, c), k in found.items():
        if listed[f, c] != k:
            bad += 1
            print(f"places: crates/{f.replace('/', '/src/', 1)}:{at[f, c]}: {k} times here, {listed[f, c]} in places.txt: {c}")
    for f, c in listed:
        if (f, c) not in found:
            bad += 1
            print(f"places: in places.txt and no longer in the code: {f}: {c}")
    for d in sorted((root / "crates").iterdir()):
        if d.is_dir() and (d.name in CRATES) == (d.name in EXCUSED):
            bad += 1
            print(f"places: crates/{d.name} stands neither in CRATES nor in EXCUSED of this script, or in both")
        elif d.name in QUIET:
            for f in sorted((d / "src").rglob("*.rs")):
                for n, code in lines(f.read_text(), f.name):
                    if WAYS_IN.search(code):
                        bad += 1
                        print(f"places: {f.relative_to(root)}:{n}: a way in, in a crate that is excused: {code}")
    # A new way to look into the shared pages would not be in DOORS.
    src = (root / "crates/flurry/src/place.rs").read_text()
    body = re.search(r"\nimpl Pages \{\n(.*?)\n\}\n", src, re.S)
    if not body or set(re.findall(r"\bfn (\w+)", body[1])) != PAGES or not re.search(r"pub\(crate\) struct Pages \{\n    at: \*mut u8,\n    len: usize,\n\}", src):
        bad += 1
        print("places: `Pages` has other doors than DOORS and PAGES in this script know")
    # Every proof that the table names exists.
    names = set()
    for crate in CRATES:
        for f in (root / "crates" / crate / "src").rglob("*.rs"):
            names |= set(re.findall(r"#\[kani::proof\](?:\s*#\[[^\n]*\])*\s*fn (\w+)", f.read_text()))
    for p in sorted({p for w in why.values() for p in re.findall(r"proof (\w+)", w)} - names):
        bad += 1
        print(f"places: places.txt names a proof that does not exist: {p}")
    if not bad:
        print(f"places: {sum(found.values())} places in {len({f for f, _ in found})} files, all listed")
    return bad > 0


sys.exit(main())
