#!/usr/bin/env python3
"""The model of who sees which guest page (README.md), searched by TLC.

  run.py               no fault: nothing may be violated. Then each planted fault, which must be found, and each situation, which must be reached
  run.py --long S      no fault only, in the larger sizes, at most S seconds each
  run.py --one K=V ..  one search with these sizes, and its trace, e.g. --one Faults='{"oldread"}' Page='{1, 2}'

A search whose model, sizes and TLC are those of an earlier run isn't run again (../proven.py), except with --one; --no-cache runs it.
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
HOLD = "Right KernelView PlanRight Belief RunningView Alone FreeUnseen ColdUnseen OwnPlace Same"
SIZES = dict(CPU="{c1, c2}", Space="{1, 2}", Worker="{w1, w2}", Machine="{1, 2}", Frame="{f1, f2, f3}", Page="{1}", Val="{0, v1}",
             Faults="{}", Steps="2", Queue="3", Marks="FALSE", Node="{1, 2, 3, 4}", More="{}")
# One CPU, with processes and machines that take turns; two CPUs in one process.
ALONE = {"CPU": "{c1}", "Frame": "{f1, f2}", "Steps": "1", "Queue": "2"}
TWO = {"Frame": "{f1, f2}", "Space": "{1}", "Machine": "{1}", "Steps": "1", "Queue": "2"}
# Two processes, two pages and plans: with one page a plan without it is no plan.
GONE = ALONE | {"Machine": "{1}", "Page": "{1, 2}", "Worker": "{w1}", "Queue": "1", "More": '{"plan"}'}
COLD = ALONE | {"Frame": "{f1, f2, f3}", "More": '{"cold"}'}
# Name, what goes wrong, sizes, the invariants of which one must notice.
FAULTS = [
    ("oldread", "a write ahead of the guest leaves our kernel's own table as it was", {}, "KernelView"),
    ("forknowait", "fork goes on before the other threads have lost their write rights", {}, "RunningView"),
    ("nolimbo", "the count of a frame is lowered before the unmaps are done", {}, "RunningView Alone FreeUnseen"),
    ("nodegiven", "unmap gives up a node that a fork shares, instead of its pages (06259f72)", {}, "Alone"),
    ("mapgiven", "the map of an ended process gives up its nodes at once (main before 0002)", {}, "Alone"),
    ("mapgiven", "the same between a machine and its copy, without any fork", {"Faults": '{"mapgiven", "onlycopies"}'}, "Alone"),
    ("notold", "nobody waits for the other threads after a page was replaced", {}, "RunningView Alone FreeUnseen"),
    ("noempty", "a used process keeps the mappings of the one before", {}, "RunningView Belief"),
    ("anyone", "a used process goes to any machine", {"Marks": "TRUE"}, "OwnPlace"),
    ("nowipe", "a place goes on without being wiped", {"Marks": "TRUE"}, "OwnPlace"),
    ("nodiffer", "a process prepared for the template is used for a copy that has changed since", ALONE | {"More": '{"plan"}'}, "Belief RunningView"),
    ("goneleft", "a page that the template has and the copy hasn't any more stays mapped in a prepared process", GONE, "Belief RunningView"),
    ("nostale", "our kernel writes to a process that isn't loaded, and doesn't note the page", ALONE | {"More": '{"plan", "behind"}'}, "KernelView PlanRight Belief"),
    ("noattn", "the same, noted, but nobody is made to look at the note", TWO | {"More": '{"behind"}'}, "RunningView"),
    ("staleleft", "a copy of a machine gets the plan, but not the note", ALONE | {"More": '{"plan", "behind"}'}, "PlanRight"),
    ("laterleft", "a machine is laid out anew, and the plan that a thread made of it before stays", ALONE | {"More": '{"plan", "behind"}'}, "PlanRight Belief"),
    ("backblind", "going back to a snapshot, pages aren't compared", ALONE | {"More": '{"back"}'}, "PlanRight Belief"),
    ("backkept", "going back to a snapshot, the processes are kept (PK_KEEP=1)", ALONE | {"More": '{"back"}', "Marks": "TRUE"}, "OwnPlace"),
    ("coldplan", "a process prepared in advance has pages mapped that nobody has read from the disk (main before 22dda967)", COLD | {"More": '{"plan", "cold"}'}, "ColdUnseen"),
    ("coldearly", "a page counts as there as soon as somebody begins to read it", COLD, "ColdUnseen"),
    ("coldcopy", "a write to a shared page copies it before it is there", COLD, "Right ColdUnseen"),
]
REACH = [
    ("NeverBothRun", "two threads of one process run", {}),
    ("NeverTwoMachines", "two machines run", {}),
    ("NeverOldView", "a thread can still write to a page that has been replaced", {}),
    ("NeverLimbo", "a frame in limbo that another thread still sees", {}),
    ("NeverReused", "a used process that still has to lose its old mappings", {}),
    ("NeverShared", "a frame of two machines", {}),
    ("NeverCopyLeft", "a process has ended, a thread of it still runs, and sees a page that a copy of the machine has", {}),
    ("NeverDiffer", "a prepared process that still has to be told what differs", ALONE | {"More": '{"plan", "behind"}'}),
    ("NeverBack", "a machine that went back to a snapshot runs, with pages mapped", ALONE | {"More": '{"back"}'}),
    ("NeverBehind", "a thread runs while our kernel replaced its page behind its back", TWO | {"More": '{"behind"}'}),
    ("NeverCold", "a machine that was stored runs, and a page of it is still on the disk", COLD),
    ("NeverComing", "a page that two machines share is on its way", COLD),
]


def config(sizes, inv):
    o = SIZES | sizes
    names = sorted(set(re.findall(r"\b[cwfv]\d\b", " ".join(o.values()))))
    return "SPECIFICATION Spec\nCONSTANTS\n" + "".join(f"  {k} = {v}\n" for k, v in [*o.items(), *zip(names, names)]) \
        + f"CONSTRAINT Small\nSYMMETRY Names\nVIEW Look\nCHECK_DEADLOCK FALSE\nINVARIANTS {inv}\n"


@functools.cache
def prover():
    java = subprocess.run(["java", "-version"], capture_output=True, text=True, check=True).stderr
    return proven.tool(TOOLS / "tlc") + java


def search(sizes, inv, limit, right):
    """What tlc() found, from an earlier run if there was one of the same search. `right` says whether it is as expected: only that is kept."""
    k = proven.key({"Pages.tla": (HERE / "Pages.tla").read_bytes(), "Pages.cfg": config(sizes, inv)}, prover=prover(), how=inspect.getsource(tlc))
    if (old := proven.get(k)) and right(old[0]):
        return old[0], old[1] + " (as before)"
    said = tlc(sizes, inv, limit)
    if right(said[0]):
        proven.put(k, said)
    return said


def tlc(sizes, inv, limit, show=False):
    """What was found: the name of a violated invariant, "" for none, None if it did not end; then states, depth, seconds."""
    with tempfile.TemporaryDirectory(prefix="pages.") as d:
        (Path(d) / "Pages.cfg").write_text(config(sizes, inv))
        shutil.copy(HERE / "Pages.tla", d)
        cmd = ["java", f"-Xmx{os.environ.get('SNOWGLOB_TLC_HEAP', '4g')}", "-XX:+UseParallelGC", "-cp", f"{TOOLS}/tlc/classes:{TOOLS}/tlc/lib/*", "tlc2.TLC",
               "-nowarning", "-noGenerateSpecTE", "-difftrace", "-metadir", d + "/meta", "-workers", os.environ.get("J", "auto"), "-config", "Pages.cfg", "Pages.tla"]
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
        for name, s in LONG:
            found, facts = search(s, HOLD, int(a[1]), lambda found: found == "")
            bad += say(not found, f"{name}: {found or ('nothing violated' if found == '' else 'nothing violated so far, NOT COMPLETE')}: {facts}")
        return bad > 0
    for name, s in QUICK:
        found, facts = search(s, HOLD, 600, lambda found: found == "")
        bad += say(found == "", f"{name}: {found or 'nothing violated' if found is not None else 'did not end'}: {facts}")
    for name, what, s, inv in FAULTS:
        found, facts = search({"Faults": f'{{"{name}"}}'} | s, HOLD, 300, lambda found: found in inv.split())
        bad += say(found in inv.split(), f"planted, {what}: {found or 'NOT NOTICED'}: {facts}")
    for name, what, s in REACH:
        found, facts = search(s, name, 300, lambda found: found == name)
        bad += say(found == name, f"reached: {what}: {facts}" if found else f"never reached: {what}")
    return bad > 0


QUICK = [
    ("one process with two threads and two pages", {"Space": "{1}", "Machine": "{1}", "Page": "{1, 2}", "Steps": "1"}),
    ("the same with two frames, while our kernel replaces pages behind its back", TWO | {"Page": "{1, 2}", "More": '{"behind"}'}),
    ("the same with one page, and a plan and prepared processes", TWO | {"More": '{"plan", "behind"}'}),
]
LONG = [
    ("one CPU, one process with two pages, a plan, and pages replaced behind its back", ALONE | {"Space": "{1}", "Machine": "{1}", "Page": "{1, 2}", "More": '{"plan", "behind"}'}),
    ("one CPU, two processes with plans", ALONE | {"Machine": "{1}", "Worker": "{w1}", "Queue": "1", "More": '{"plan"}'}),
    ("one CPU, two processes with two pages and plans", GONE),
    ("one CPU, two machines, of which one goes back to the other", ALONE | {"Worker": "{w1}", "Queue": "1", "More": '{"back"}'}),
    ("one CPU, a machine that was stored beside the one it came from", ALONE | {"Worker": "{w1}", "Queue": "1", "More": '{"cold"}'}),
    ("one CPU, two machines, all of it", ALONE | {"More": '{"plan", "behind", "back", "cold"}'}),
    ("two processes, two machines, one page, one change in each turn", {"Steps": "1", "Queue": "2"}),
]
if __name__ == "__main__":
    sys.exit(main())
