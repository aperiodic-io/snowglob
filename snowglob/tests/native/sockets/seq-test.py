#!/usr/bin/env python3
"""seq-test.py [--plant]: what seq.py's `allowed` excuses, on made-up pairs of outputs (Linux, snowglob). An excuse that grows hides the
faults the random sequences are there to find. --plant, the control: an excuse as broad as one that was nearly merged (#334) must fail it."""
import importlib.util, pathlib, re, sys

spec = importlib.util.spec_from_file_location("seq", pathlib.Path(__file__).resolve().parent / "seq.py")
seq = importlib.util.module_from_spec(spec)
spec.loader.exec_module(seq)

# A listener with a full queue (backlog 0, one in it), and a blocking connect there in the background.
FULL = ["sock 0 2 1 0 -> 0 | 0:14", "listen 0 0 -> 0 | 0:0", "sock 1 2 1 0 -> 0 | 0:0 1:14", "connect 1 10 0 -> 0 | 0:1 1:4",
        "sock 2 2 1 0 -> 0 | 0:1 1:4 2:14", "bg connect 2 10 0 -> waits | 0:1 1:4 2:0"]
# A connect on the same socket that the itimer ends: Linux's SYN_SENT goes on, snowglob lets it in (crystal's `connect_interrupted`).
EINTR = "connect 2 10 0 -> EINTR | 0:1 1:4 2:0"
# A socket bound to 127.0.0.1 and the port of 1, shut down; a connect from it to 0.0.0.0 and the port of 4, which is the same (seq.c: % 3).
# States with neither POLLOUT alone (4) nor 14: after a `bg connect`, those take an older "self-connection" excuse of seq.py.
P = "0:1 1:5 2:0 3:10"
SELF = ["sock 3 2 1 0 -> 0 | " + P, "bind 3 0 1 -> 0 | " + P, "shutdown 3 2 -> 0 | " + P]
CONN = "connect 3 1 4 -> "
# (what, the lines after FULL natively, in snowglob, the excuse or None)
CASES = [
    ("the socket that still waits is writable, with no EINTR (#332)",
     ["poll 2 4 0 -> 0 0 | 0:1 1:4 2:0"], ["poll 2 4 0 -> 0 0 | 0:1 1:4 2:4"], None),
    ("another socket loses POLLOUT", ["name 2 1 -> ENOTCONN | 0:1 1:4 2:0"], ["name 2 1 -> ENOTCONN | 0:1 1:0 2:0"], None),
    ("the listener gains POLLOUT", ["name 2 1 -> ENOTCONN | 0:1 1:4 2:0"], ["name 2 1 -> ENOTCONN | 0:5 1:4 2:0"], None),
    # (With a socket that polls 0x14 on the line, the older "self-connection" excuse takes it, on main too.)
    ("POLLOUT differs after the join",
     ["shutdown 2 2 -> 0 | 0:1 1:4 2:1c", "join -> back: ECONNRESET | 0:1 1:4 2:14", "close 2 -> 0 | 0:1 1:4"],
     ["shutdown 2 2 -> 0 | 0:1 1:4 2:1c", "join -> back: ECONNRESET | 0:1 1:4 2:14", "close 2 -> 0 | 0:1 1:0"], None),
    ("a call's result differs", [EINTR], ["connect 2 10 0 -> EALREADY | 0:1 1:4 2:0"], None),
    ("after EINTR the socket is writable here only", [EINTR, "name 2 1 -> ENOTCONN | 0:1 1:4 2:0"],
     [EINTR, "name 2 1 -> ENOTCONN | 0:1 1:4 2:4"], "full listener"),
    ("after EINTR it is writable on Linux only", [EINTR, "name 2 1 -> ENOTCONN | 0:1 1:4 2:4"],
     [EINTR, "name 2 1 -> ENOTCONN | 0:1 1:4 2:0"], None),
    ("after EINTR another socket differs", [EINTR, "name 2 1 -> ENOTCONN | 0:1 1:4 2:0"],
     [EINTR, "name 2 1 -> ENOTCONN | 0:1 1:0 2:4"], None),
    ("after EINTR a call's result differs", [EINTR, "name 2 1 -> ENOTCONN | 0:1 1:4 2:0"],
     [EINTR, "name 2 1 -> 127.0.0.1 | 0:1 1:4 2:4"], None),
    ("EINTR on another socket than the one that waits", ["connect 1 10 0 -> EINTR | 0:1 1:4 2:0", "name 2 1 -> ENOTCONN | 0:1 1:4 2:0"],
     ["connect 1 10 0 -> EINTR | 0:1 1:4 2:0", "name 2 1 -> ENOTCONN | 0:1 1:4 2:4"], None),
    ("after EINTR, a join that ended nothing with EINTR",
     [EINTR, "join -> back: ECONNREFUSED | 0:1 1:4 2:0", "name 2 1 -> ENOTCONN | 0:1 1:4 2:0"],
     [EINTR, "join -> back: ECONNREFUSED | 0:1 1:4 2:0", "name 2 1 -> ENOTCONN | 0:1 1:4 2:4"], None),
    # The join's signal ends the connect in the background, the last one that waited there.
    ("the join ends the connect in the background with EINTR", ["join -> back: EINTR | 0:1 1:4 2:0"], ["join -> back: EINTR | 0:1 1:4 2:4"],
     "full listener"),
    ("the join has to end it, with EINTR", ["join -> asleep | 0:1 1:4 2:0"], ["join -> asleep | 0:1 1:4 2:4"], "full listener"),
    ("and the next join", ["join -> back: EINTR | 0:1 1:4 2:0", "join -> - | 0:1 1:4 2:0", "name 2 1 -> ENOTCONN | 0:1 1:4 2:0"],
     ["join -> back: EINTR | 0:1 1:4 2:0", "join -> - | 0:1 1:4 2:0", "name 2 1 -> ENOTCONN | 0:1 1:4 2:4"], None),
    ("the join ends something else with EINTR", ["bg recv 1 10 0 -> waits | 0:1 1:4 2:0", "join -> back: EINTR | 0:1 1:4 2:0"],
     ["bg recv 1 10 0 -> waits | 0:1 1:4 2:0", "join -> back: EINTR | 0:1 1:4 2:4"], None),
    # A TCP socket that connects to the port it is bound to connects to itself on Linux, which we refuse (`own_port`).
    ("a connect after shutdown to the socket's own port", SELF + [CONN + "ECONNABORTED | " + P], SELF + [CONN + "ECONNREFUSED | " + P],
     "self-connection"),
    ("to another port", SELF[:-1] + ["connect 3 1 5 -> ECONNABORTED | " + P], SELF[:-1] + ["connect 3 1 5 -> ECONNREFUSED | " + P], None),
    ("to an address other than loopback's", SELF + ["connect 3 2 4 -> ECONNABORTED | " + P], SELF + ["connect 3 2 4 -> ECONNREFUSED | " + P], None),
    ("after a bind that failed", [SELF[0], "bind 3 0 1 -> EADDRINUSE | " + P, SELF[2], CONN + "ECONNABORTED | " + P],
     [SELF[0], "bind 3 0 1 -> EADDRINUSE | " + P, SELF[2], CONN + "ECONNREFUSED | " + P], None),
    ("from a socket that took the number since", SELF + ["close 3 -> 0 | " + P, SELF[0], CONN + "ECONNABORTED | " + P],
     SELF + ["close 3 -> 0 | " + P, SELF[0], CONN + "ECONNREFUSED | " + P], None),
]


def broad(seq_, a, b, i):
    """The excuse of the control: any POLLOUT, anywhere, after any `bg connect … waits`."""
    x, y = a[i], b[i]
    no = lambda l: re.sub(r":([0-9a-f]+)\b", lambda m: ":%x" % (int(m[1], 16) & ~4), l.split(" |")[-1])
    if no(x) == no(y) and x.split(" |")[0] == y.split(" |")[0] and any(re.match(r"bg connect .* waits", l) for l in a[:i + 1]):
        return "full listener"
    return real(seq_, a, b, i)


real = seq.allowed
if sys.argv[1:] == ["--plant"]:
    seq.allowed = broad
elif sys.argv[1:]:
    sys.exit("usage: seq-test.py [--plant]")
bad = 0
for what, n, m, want in CASES:
    a, b = FULL + n, FULL + m
    d = seq.differ(a, b)
    got = seq.allowed(FULL, a, b, d) if d is not None else "no difference"
    if got != want:
        bad += 1
        print(f"FAIL  {what}: allowed says {got!r}, not {want!r}")
planted = sys.argv[1:] == ["--plant"]
if planted:
    print("the control: the broad excuse " + ("was found" if bad else "was NOT found"))
    sys.exit(0 if bad else 1)
print(f"seq-test: {len(CASES)} cases, {bad} wrong")
sys.exit(bad > 0)
