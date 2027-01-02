#!/usr/bin/env python3
"""seq-test.py [--plant]: what seq.py's `allowed` excuses, on made-up pairs of outputs (Linux, snowglob). An excuse that grows hides the
faults the random sequences are there to find. --plant, the control: an excuse as broad as the one of #342 must fail it."""
import importlib.util, pathlib, re, sys

spec = importlib.util.spec_from_file_location("seq", pathlib.Path(__file__).resolve().parent / "seq.py")
seq = importlib.util.module_from_spec(spec)
spec.loader.exec_module(seq)

# A TCP socket with a name, and another one.
BOUND = ["sock 0 2 1 0 -> 0 | 0:14", "bind 0 0 0 -> 0 | 0:14", "sock 1 2 1 0 -> 0 | 0:14 1:14"]
# (what, the lines before, the last line natively, in snowglob, the excuse or None)
CASES = [
    # A blocking connect to its own name, in the background: Linux's connects to itself, ours is refused (#342).
    ("a socket connects to itself", BOUND, "bg connect 0 10 0 -> at once | 0:4 1:14", "bg connect 0 10 0 -> at once | 0:14 1:14",
     "self-connection"),
    ("and a copy of it says the same", BOUND + ["dup 0 5 -> 0 | 0:14 1:14 5:14"], "bg connect 0 10 0 -> at once | 0:4 1:14 5:4",
     "bg connect 0 10 0 -> at once | 0:14 1:14 5:14", "self-connection"),
    ("through its copy", BOUND + ["dup 0 5 -> 0 | 0:14 1:14 5:14"], "bg connect 5 10 0 -> at once | 0:4 1:14 5:4",
     "bg connect 5 10 0 -> at once | 0:14 1:14 5:14", "self-connection"),
    ("another socket differs too", BOUND, "bg connect 0 10 0 -> at once | 0:4 1:4", "bg connect 0 10 0 -> at once | 0:14 1:14", None),
    ("a copy that was closed and its number used again", BOUND + ["dup 0 5 -> 0 | 0:14 1:14 5:14", "close 5 -> 0 | 0:14 1:14",
     "sock 5 2 1 0 -> 0 | 0:14 1:14 5:14"], "bg connect 0 10 0 -> at once | 0:4 1:14 5:4",
     "bg connect 0 10 0 -> at once | 0:14 1:14 5:14", None),
    ("a connect to another socket's name", BOUND, "bg connect 1 10 0 -> at once | 0:14 1:4", "bg connect 1 10 0 -> at once | 0:14 1:14",
     None),
    # What #342 found: any ":4" against any ":14" after any background connect.
    ("a recv that answers otherwise after it", BOUND[:1] + ["sock 1 2 1 0 -> 0 | 0:14 1:14", "bg connect 1 10 0 -> at once | 0:14 1:4",
     "join -> back: 0 | 0:14 1:4"], "recv 1 100 0 0 -> 5 hello | 0:4 1:4", "recv 1 100 0 0 -> EAGAIN | 0:14 1:14", None),
    ("the answers differ", BOUND, "bg connect 0 10 0 -> at once | 0:4 1:14", "bg connect 0 10 0 -> waits | 0:14 1:14", None),
    ("the other way round", BOUND, "bg connect 0 10 0 -> at once | 0:14 1:14", "bg connect 0 10 0 -> at once | 0:4 1:14", None),
    ("another state", BOUND, "bg connect 0 10 0 -> at once | 0:5 1:14", "bg connect 0 10 0 -> at once | 0:14 1:14", None),
    ("a line after it", BOUND + ["bg connect 0 10 0 -> at once | 0:14 1:14"], "name 0 1 -> ENOTCONN | 0:4 1:14",
     "name 0 1 -> ENOTCONN | 0:14 1:14", None),
    # Seed 204158284 on main: a connect that waits at a full listener polled as a fresh socket here (#332), which the old rule hid.
    ("a connect that waits at a full listener", ["sock 0 2 1 1 -> 0 | 0:14", "listen 0 0 -> 0 | 0:0", "sock 1 2 1 0 -> 0 | 0:0 1:14",
     "connect 1 10 0 -> 0 | 0:1 1:4", "sock 3 2 1 1 -> 0 | 0:1 1:4 3:14"], "bg connect 3 10 0 -> waits | 0:1 1:4 3:0",
     "bg connect 3 10 0 -> waits | 0:1 1:4 3:14", None),
]


def broad(seq_, a, b, i):
    """The excuse of the control, as it was before #342."""
    if any(l.startswith("bg connect") for l in a[:i + 1]) and re.search(r":4\b", a[i]) and re.search(r":14\b", b[i]):
        return "self-connection"
    return real(seq_, a, b, i)


real = seq.allowed
planted = sys.argv[1:] == ["--plant"]
if planted:
    seq.allowed = broad
elif sys.argv[1:]:
    sys.exit("usage: seq-test.py [--plant]")
bad = 0
for what, before, n, m, want in CASES:
    a, b = before + [n], before + [m]
    d = seq.differ(a, b)
    got = seq.allowed(before, a, b, d) if d is not None else "no difference"
    if got != want:
        bad += 1
        print(f"FAIL  {what}: allowed says {got!r}, not {want!r}")
if planted:
    print("the control: the broad excuse " + ("was found" if bad else "was NOT found"))
    sys.exit(0 if bad else 1)
print(f"seq-test: {len(CASES)} cases, {bad} wrong")
sys.exit(bad > 0)
