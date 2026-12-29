#!/usr/bin/env python3
"""That kernel.py tells a failure of its own apart from an answer of a filter, and that its own heap can't take the places it calls from.

  kernel-test.py           with the Python of run.sh, which has z3

On 27 December 2026 the step `filters` failed once in a long run: "the calls were not made", a child that ended with 98. That was the
checker's child failing before its first call, not a filter, and it said so in a way that read like a result. python3 is not PIE here:
its heap begins anywhere in the first GiB and grows upwards, over the fixed places 0x10000000 to 0x10010000 after enough of a run."""
import ctypes
import mmap
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
# The children below begin as a first start: a count of starts that this program got (kernel.py may have started it again) is not theirs.
FIRST = {k: v for k, v in os.environ.items() if k != "KERNEL_PY_STARTS"}
sys.path.insert(0, str(HERE))
import kernel  # noqa: E402

bad = 0


def say(ok, what, why=""):
    global bad
    bad += not ok
    print(f"{'ok   ' if ok else 'WRONG'} {what}" + (f": {why}" if why else ""), flush=True)


# A place that the checker's own memory holds: the child can't put the code there, and that is the harness's failure, said as such.
held = mmap.mmap(-1, 8192)
page = ctypes.addressof(ctypes.c_char.from_buffer(held))
try:
    kernel.compare([[0x06, 0, 0, 0x7FFF0000]], [page + 0x100], 1, 0)
    say(False, "a place that the checker holds itself", "compare went on")
except Exception as e:
    harness = type(e).__name__ == "Harness" and "not a result of the filter" in str(e) and f"{page:x}" in str(e)
    say(harness, "a place that the checker holds itself is the checker's failure, with who holds it", f"{type(e).__name__}: {str(e)[:300]}")

# A child that fails in Python says why, also where it has closed its stderr; one that returns ends with 98 as before (pairs counts on it).
try:
    kernel.in_child(lambda m: [__import__("os").dup2(__import__("os").open("/dev/null", 1), 2), 1 / 0])
    say(False, "a child whose Python fails", "nothing was raised")
except Exception as e:
    say(type(e).__name__ == "Harness" and "ZeroDivisionError" in str(e), "a child whose Python fails, with its stderr closed", f"{type(e).__name__}: {str(e)[:200]}")
_, status = kernel.in_child(lambda m: None)
say(status == 98 << 8, "a child that returns ends with 98", f"status {status}")

# The heap may not grow over the low places. Only a Python whose heap begins below them can show it: start one until it does.
CHILD = f"""
import ctypes, sys
sys.path.insert(0, {str(HERE)!r})
start = next(int(l.split("-")[0], 16) for l in open("/proc/self/maps") if "[heap]" in l)
if start >= 0x10000000:
    print("high"); sys.exit()
import kernel
c = ctypes.CDLL(None, use_errno=True)
c.syscall.restype, c.munmap.argtypes = ctypes.c_long, [ctypes.c_void_p, ctypes.c_size_t]
if sys.argv[1] == "control":
    c.munmap(0x10000000, 0x10000)
print("over" if c.syscall(12, ctypes.c_long(0x10008000)) >= 0x10008000 else "held")
"""


def low(how):
    for _ in range(100):
        out = subprocess.run([sys.executable, "-I", "-c", CHILD, how], capture_output=True, text=True, env=FIRST)
        word = out.stdout.strip() or out.stderr.strip()[-300:]
        if word != "high":
            return word
    return "not run: no heap began below 0x10000000 in 100 tries"


# A heap that already lies over the places when kernel.py is imported (it began just below them: 27 December 2026, 2 of 3 landings): the
# program starts once more, where its heap begins elsewhere, and goes on. The control may not start again, and must fail.
COVERED = f"""
import ctypes, os, sys
sys.path.insert(0, {str(HERE)!r})
if "KERNEL_PY_STARTS" not in os.environ:
    c = ctypes.CDLL(None)
    c.sbrk.restype, c.sbrk.argtypes = ctypes.c_void_p, [ctypes.c_long]
    now = c.sbrk(0)
    if now >= 0x10000000:
        print("high"); sys.exit()
    c.sbrk(0x10020000 - now)
    if sys.argv[1] == "control":
        os.environ["KERNEL_PY_STARTS"] = "99"
import kernel
print("ran", os.environ.get("KERNEL_PY_STARTS"))
"""


def covered(how):
    for _ in range(100):
        out = subprocess.run([sys.executable, "-I", "-c", COVERED, how], capture_output=True, text=True, env=FIRST)
        word = out.stdout.strip() or out.stderr.strip()[-300:]
        if word != "high":
            return word
    return "not run: no heap began below 0x10000000 in 100 tries"


got = covered("again")
say(got.startswith("ran ") and got != "ran 99", "a heap that lies over the places at the start: the program starts once more", got)
got = covered("control")
say("Harness" in got and "taken before the checker began" in got, "control, without starting again: the same is refused", got[-200:])
got = low("held")
say(got == "held", "a heap that begins below the places can't grow over them", got)
got = low("control")
say(got == "over", "control, without the hold: the same heap grows over them", got)
print("ALL AS EXPECTED" if not bad else f"{bad} WRONG")
sys.exit(bad != 0)
