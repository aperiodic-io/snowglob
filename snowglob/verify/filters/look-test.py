#!/usr/bin/env python3
"""That capture.py leaves out a thread only when it is gone, and never one that lives.

  look-test.py [plant]      as root (PTRACE_SECCOMP_GET_FILTER needs it); plant: the control, which must fail

A process under a filter starts threads that end at once, all the time, as the server's do while it builds a template, and keeps one
thread alive that has no name. capture.py `look` is asked about all of them for a while. It must answer for the living one every time,
with its empty name, which prove.py then does not know (WRONG); it may leave out only threads that are gone, and must have met some, or
the race was not there. It must never fail on one that ends while it looks: that was seen on 27 December 2026, a thread of the server
without a name and so unknown to the table, during the build of the template that keeps an image helper waiting.

The control takes the protection away in capture.py itself: every thread counts as gone. Then the living one is left out."""
import ctypes
import importlib.util
import os
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("capture", HERE / "capture.py")
capture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(capture)

# The child: one filter that allows everything (no_new_privs first), a thread without a name, and threads that end at once.
CHILD = r"""
import ctypes, sys, threading
libc = ctypes.CDLL(None, use_errno=True)
class Insn(ctypes.Structure): _fields_ = [("code", ctypes.c_ushort), ("jt", ctypes.c_ubyte), ("jf", ctypes.c_ubyte), ("k", ctypes.c_uint)]
class Prog(ctypes.Structure): _fields_ = [("len", ctypes.c_ushort), ("filter", ctypes.POINTER(Insn))]
allow = (Insn * 1)(Insn(0x06, 0, 0, 0x7fff0000))
assert libc.prctl(38, 1, 0, 0, 0) == 0
assert libc.syscall(317, 1, 0, ctypes.byref(Prog(1, allow))) == 0
named = threading.Event()
def nameless():
    libc.prctl(15, b"", 0, 0, 0)
    print(libc.syscall(186), flush=True)
    named.set()
    threading.Event().wait()
threading.Thread(target=nameless, daemon=True).start()
named.wait()
while True:
    ts = [threading.Thread(target=lambda: None) for _ in range(8)]
    for t in ts: t.start()
    for t in ts: t.join()
"""


def main():
    plant = sys.argv[1:] == ["plant"]
    if plant:
        capture.gone = lambda pid, t: True
    child = subprocess.Popen([sys.executable, "-I", "-c", CHILD], stdout=subprocess.PIPE, text=True)
    try:
        living = int(child.stdout.readline())
        asked = left = 0
        wrong = []
        t0 = time.time()
        while time.time() - t0 < 5:
            for x in Path(f"/proc/{child.pid}/task").iterdir():
                t = int(x.name)
                asked += 1
                try:
                    seen = capture.look(child.pid, t)
                except (OSError, AssertionError, TypeError) as e:
                    wrong.append(f"thread {t}: {type(e).__name__} {e}")
                    continue
                if seen is None:
                    left += t != living
                    if t == living:
                        wrong.append(f"the living thread {t} without a name was left out")
                elif t == living and seen != ("", seen[1]):
                    wrong.append(f"the living thread {t} has the name {seen[0]!r}")
                elif not seen[1]:
                    wrong.append(f"thread {t} has no filter")
                elif seen[0] == "" and t != living:
                    wrong.append(f"thread {t} that ended was taken, with no name")
        if left == 0:
            wrong.append("no thread ended while we looked: the race was not there")
        for w in sorted(set(wrong))[:10]:
            print(f"WRONG {w}")
        print(f"{asked} looks, {left} at threads that had ended, {len(wrong)} wrong")
        return 1 if wrong else 0
    finally:
        child.kill()
        child.wait()


if __name__ == "__main__":
    sys.exit(main())
