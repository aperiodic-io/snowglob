#!/usr/bin/env python3
"""The model of the log's writes, checkpoints and recovery (README.md), searched by TLC.

  run.py               no fault: nothing may be violated. Then each planted fault, which must be found.
  run.py --one K=V ..  one search with these sizes, and its trace, e.g. --one Faults='{"ackbeforeflush"}'
  run.py --long S      no fault only, in the larger size, at most S seconds

A search whose model, sizes and TLC are those of an earlier run isn't run again (../proven.py),
except with --one; --no-cache runs it.
Needs Java and TLC as ../tools.sh installs it; without them: exit status 77.
"""
import functools
import inspect
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import proven

TOOLS = Path(os.environ.get("SNOWGLOB_VERIFY_TOOLS") or Path.home() / ".cache/snowglob-verify")
HOLD = "NoLostAck NoInvented CheckpointSafe WitnessHonest RetireSafe Monotonic"
SIZES = dict(Rec="{r1, r2}", Seg="{s1, s2}", Session="{a}", Faults="{}", SegSize="2",
             MaxPos="5")
# `None` is a Python keyword; it is added to the config below.
NONE = ("None", "None")
# A smaller size for the planted faults: each is found fast, and a fault that needs
# more room than this is named in README.md.
SMALL = dict(MaxPos="4")
# Name, what goes wrong, sizes, the invariants of which one must notice.
FAULTS = [
    ("ackbeforeflush", "a record is acknowledged before its flush (wal.rs, `commit`)",
     {}, "NoLostAck Monotonic"),
    ("retireearly", "the log is cut before every session's checkpoint covers it "
     "(wal.rs, `retire`; STORAGE_CONTRACT, F1)", {}, "RetireSafe"),
    ("witnesslie", "the second witness says more than was durable (wal.rs, `note`)",
     {}, "WitnessHonest"),
    ("resumeearly", "a start goes on without writing back what it read (`settle`; "
     "STORAGE_CONTRACT, C4)", {}, "NoLostAck"),
]


def config(sizes, inv):
    o = SIZES | sizes
    names = sorted(set(re.findall(r"\b[rsab]\d?\b", " ".join(o.values()))))
    return "SPECIFICATION Spec\nCONSTANTS\n" + "".join(f"  {k} = {v}\n" for k, v in [*o.items(), NONE, *zip(names, names)]) \
        + f"CONSTRAINT Small\nCHECK_DEADLOCK FALSE\nINVARIANTS {inv}\n"


@functools.cache
def prover():
    java = subprocess.run(["java", "-version"], capture_output=True, text=True, check=True).stderr
    return proven.tool(TOOLS / "tlc") + java


def search(sizes, inv, limit, right):
    """What tlc() found, from an earlier run if there was one of the same search. `right` says whether it is as expected: only that is kept."""
    k = proven.key({"Wal.tla": (HERE / "Wal.tla").read_bytes(), "Wal.cfg": config(sizes, inv)}, prover=prover(), how=inspect.getsource(tlc))
    if (old := proven.get(k)) and right(old[0]):
        return old[0], old[1] + " (as before)"
    said = tlc(sizes, inv, limit)
    if right(said[0]):
        proven.put(k, said)
    return said


def tlc(sizes, inv, limit, show=False):
    """What was found: the name of a violated invariant, "" for none, None if it did not end; then states, depth, seconds."""
    with tempfile.TemporaryDirectory(prefix="wal.") as d:
        (Path(d) / "Wal.cfg").write_text(config(sizes, inv))
        shutil.copy(HERE / "Wal.tla", d)
        cmd = ["java", f"-Xmx{os.environ.get('SNOWGLOB_TLC_HEAP', '4g')}", "-XX:+UseParallelGC", "-cp", f"{TOOLS}/tlc/classes:{TOOLS}/tlc/lib/*", "tlc2.TLC",
               "-nowarning", "-noGenerateSpecTE", "-difftrace", "-metadir", d + "/meta", "-workers", os.environ.get("J", "auto"), "-config", "Wal.cfg", "Wal.tla"]
        t = time.time()
        p = subprocess.Popen(cmd, cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        try:
            out, late = p.communicate(timeout=limit)[0], False
        except subprocess.TimeoutExpired:
            p.kill()
            out, late = p.communicate()[0], True
        t = time.time() - t
    if show:
        print(out)
    bad = re.search(r"Invariant (\w+) is violated", out)
    n = re.findall(r"([\d,]+) distinct states found", out)
    depth = re.findall(r"(?:Progress\(|state graph search is )(\d+)", out)
    facts = f"{n[-1] if n else 0} states, {depth[-1] if depth else 0} steps deep, {t:.0f} s"
    if bad:
        return bad[1], facts
    if "No error has been found" in out:
        return "", facts
    if late:
        return None, facts
    sys.exit("TLC failed:\n" + out[max(out.find("Error:"), 0):][:1200])


def say(ok, text):
    print(f"{'ok   ' if ok else 'WRONG'} {text}", flush=True)
    return not ok


def main():
    if not shutil.which("java") or not (TOOLS / "tlc/classes/tlc2/TLC.class").exists():
        print("skipped: Java or TLC is missing, see verify/tools.sh")
        return 77
    proven.ANEW |= "--no-cache" in sys.argv
    a = [x for x in sys.argv[1:] if x != "--no-cache"]
    if a[:1] == ["--one"]:
        found, facts = tlc(dict(x.split("=", 1) for x in a[1:] if not x.startswith("INV=")), next((x[4:] for x in a if x.startswith("INV=")), HOLD), None, True)
        print(found or "nothing found", facts)
        return bool(found)
    bad = 0
    if a[:1] == ["--long"]:
        found, facts = search({}, HOLD, int(a[1]), lambda found: found == "")
        bad += say(not found, f"the larger size: {found or ('nothing violated' if found == '' else 'nothing violated so far, NOT COMPLETE')}: {facts}")
        return bad > 0
    found, facts = search({}, HOLD, 600, lambda found: found == "")
    bad += say(found == "", f"no fault: {found or 'nothing violated' if found is not None else 'did not end'}: {facts}")
    for name, what, s, inv in FAULTS:
        found, facts = search({"Faults": f'{{"{name}"}}'} | SMALL | s, HOLD, 300, lambda found: found in inv.split())
        bad += say(found in inv.split(), f"planted, {what}: {found or 'NOT NOTICED'}: {facts}")
    return bad > 0


if __name__ == "__main__":
    sys.exit(main())
