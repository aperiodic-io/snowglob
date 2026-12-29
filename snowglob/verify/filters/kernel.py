#!/usr/bin/env python3
"""Whether bpf.py understands filters as the host kernel does. The proof is about formulas, so this is what ties it to the host.

  kernel.py GOT [CALLS]    GOT is the output of capture.py, CALLS how many random calls for each filter (default 3000)
  kernel.py GOT --plant    the controls: a translation with a fault must be found out

Each filter runs in a process of its own with every answer replaced by an errno that names the instruction that gave it. So no call is
ever made, and the way through the filter shows. The calls are made of the numbers that stand in the filter, their neighbours, and
random ones; from the places in the code that it asks for; and with the 32-bit entry of the host as well, which is another architecture.
Then: which of two filters wins, for all pairs of answers."""
import ctypes
import errno
import json
import mmap
import os
import random
import re
import signal
import struct
import sys
import traceback
from pathlib import Path

import z3

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bpf

libc = ctypes.CDLL(None, use_errno=True)
libc.mmap.restype = ctypes.c_void_p
libc.mmap.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_long]
I386 = 0x40000003
# Take the number and six arguments from the list in rdi and call the host; `syscall`, and `int 0x80` with the lower halves.
CALL64 = bytes.fromhex("53 4889fb 488b03 488b7b08 488b7310 488b5318 4c8b5320 4c8b4328 4c8b4b30 0f05")
CALL32 = bytes.fromhex("53 55 4989f8 418b00 418b5808 418b4810 418b5018 418b7020 418b7828 418b6830 cd80")
END64, END32 = bytes.fromhex("5b c3"), bytes.fromhex("5d 5b c3")
# rdi: records of 9 words (function, its seven words, result), rsi: how many. Calls them all, then ends by an instruction that does not
# exist: under a filter that refuses everything no Python can run, and there is no other way to end.
LOOP = bytes.fromhex("4989fc 4989f5 498d7c2408 41ff1424 4989442440 4983c448 49ffcd 75e9 0f0b")
RECORD = 72


def fprog(prog):
    buf = ctypes.create_string_buffer(b"".join(struct.pack("<HBBI", *i) for i in prog))
    return ctypes.create_string_buffer(struct.pack("<H6xQ", len(prog), ctypes.addressof(buf))), buf


def install(prog):
    f, _keep = fprog(prog)
    if libc.prctl(38, 1, 0, 0, 0) != 0 or libc.syscall(317, 1, 0, f) != 0:
        os._exit(99)


class Harness(Exception):
    """The checker failed in its own child, before the filter was asked: that says nothing about the filter, either way."""


def holders(a, n=8192):
    """The lines of our own map that lie over [a, a + n)."""
    out = []
    for line in Path("/proc/self/maps").read_text().splitlines():
        lo, hi = (int(x, 16) for x in line.split()[0].split("-"))
        if lo < a + n and a < hi:
            out.append(line)
    return "; ".join(out) or "nothing that the map shows"


# The fixed places of the code that calls the host. python3 is not PIE everywhere: its heap then begins anywhere in the first GiB and
# grows upwards, and after a long run it lay over them (27 December 2026). Held from the start, brk can't pass them; malloc goes on with
# mmap where brk is refused.
LOW, LOW_END = 0x10000000, 0x10010000
# A heap that began just below them may lie over them already, before this is imported (1 start in some 250): the program starts once
# more, and its heap begins elsewhere. A few times at most, so that whatever else lies there is said and not looked past for ever.
STARTS = int(os.environ.get("KERNEL_PY_STARTS", "0"))
if libc.mmap(LOW, LOW_END - LOW, 0, 0x22 | 0x100000, -1, 0) != LOW:
    if "[heap]" in holders(LOW, LOW_END - LOW) and STARTS < 5:
        os.environ["KERNEL_PY_STARTS"] = str(STARTS + 1)
        sys.stdout.flush()
        sys.stderr.flush()
        os.execv(sys.executable, sys.orig_argv)
    raise Harness(f"the places {LOW:#x} to {LOW_END:#x} are taken before the checker began: {holders(LOW, LOW_END - LOW)}")


def code_at(ip, code, end):
    """The address of a function whose call to the host is made from `ip`."""
    page = (ip - len(code)) & ~4095
    # Over our own hold, or where nothing is.
    ours = LOW <= page and page + 8192 <= LOW_END
    p = libc.mmap(page, 8192, 7, 0x22 | (0x10 if ours else 0x100000), -1, 0)
    if p != page:
        raise Harness(f"the code can't be put at {page:#x}, the checker's own memory is there: {holders(page)}")
    ctypes.memmove(ip - len(code), code + end, len(code + end))
    return ip - len(code)


def in_child(f, room=8):
    """What `f` writes into shared memory, and how it ended: 98 when `f` returns. Where it fails in Python, `Harness` with its traceback."""
    m = mmap.mmap(-1, max(room, 4096))
    r, w = os.pipe()
    pid = os.fork()
    if pid == 0:
        end = 98
        try:
            f(m)
        except BaseException:
            # Through a pipe, as some children have closed their stderr, and the end alone would look like an answer.
            end = 97
            try:
                os.write(w, traceback.format_exc()[-4000:].encode())
            except BaseException:
                pass
        os._exit(end)
    os.close(w)
    with os.fdopen(r, "rb") as p:
        why = p.read().decode(errors="replace")
    status = os.waitpid(pid, 0)[1]
    if os.WIFEXITED(status) and os.WEXITSTATUS(status) == 97:
        raise Harness(f"the checker's child failed before it was done; this is not a result of the filter:\n{why}")
    return m, status


def samples(prog, places, n, rnd):
    ks = {i[3] for i in prog if i[0] & 7 == 5 and i[0] != 0x05} | {0, 1, 0x7FFFFFFF, 0x80000000, 0xFFFFFFFF}
    ks = sorted({(k + d) & 0xFFFFFFFF for k in ks for d in (-1, 0, 1)})
    word = lambda: rnd.choice(ks) if rnd.random() < 0.8 else rnd.getrandbits(32)
    # Half of an address is seldom right by chance, and the end of a range least of all.
    top = lambda: rnd.choice([0, 0, 0, word(), 0x7000, 0x3800, 0x6FFF, rnd.randrange(0x8000)])

    def arg():
        return top() << 32 | word()

    for _ in range(n):
        a = [arg() for _ in range(6)]
        if rnd.random() < 0.3:
            a[1] = (0x700000000000 - a[0] + rnd.choice([-1, 0, 1, 4096, 1 << 32])) % (1 << 64)
        if rnd.random() < 0.5:
            a[2:5] = [rnd.choice([0, 1, 2, 3, 4, 7, 8]), rnd.choice([0x11, 0x8011, 0x22, 2]), 3]
        narrow, nr = rnd.random() < 0.1, rnd.choice(ks) if rnd.random() < 0.95 else rnd.getrandbits(32)
        if nr not in UNASKED:
            yield rnd.choice(places), narrow, nr, a


def chosen(prog, places):
    """For each jump, calls that would end elsewhere if it went the other way, or if it took `greater` for `greater or equal`; and for
    each answer a call that gets it. Random ones seldom come that far. `prog` has its answers marked."""
    whole = bpf.answer(prog)
    wanted = [whole == prog[i][3] for i in range(len(prog)) if prog[i][0] == 0x06]
    for i, (code, jt, jf, k) in enumerate(prog):
        if code & 7 != 5 or code == 0x05:
            continue
        for other in [[code, jf, jt, k]] + ([[code ^ 0x10, jt, jf, k]] if code & 0xF0 in (0x20, 0x30) else []):
            wanted.append(bpf.answer(prog[:i] + [other] + prog[i + 1:]) != whole)
    s = z3.SolverFor("QF_BV")
    s.add(bpf.ARCH == 0xC000003E, z3.Or(*[bpf.IP == p for p in places], False), *[bpf.NR != n for n in UNASKED])
    out = []
    for w in wanted:
        s.push()
        s.add(w)
        if s.check() == z3.sat:
            v = lambda x: s.model().eval(x, model_completion=True).as_long()
            out.append((v(bpf.IP), False, v(bpf.NR), [v(a) for a in bpf.ARGS]))
        s.pop()
    return out


def compare(prog, places, n, seed, translate=bpf.answer):
    """How many of the filter's answers were reached, and the calls for which the formula says another than the host gave."""
    rnd = random.Random(seed)
    marked = [[0x06, 0, 0, 0x50000 | i + 1] if c == 0x06 else [c, jt, jf, k] for i, (c, jt, jf, k) in enumerate(prog)]
    todo = sorted([*samples(prog, places, n, rnd), *chosen(marked, places)])
    results = []
    # One process for each place, as the code for neighbours would lie on top of each other.
    for ip in sorted(set(places)):
        here = [t for t in todo if t[0] == ip]

        def run(m):
            call64, call32, first = code_at(ip, CALL64, END64), code_at(0x10001000, CALL32, END32), code_at(0x10009000, CALL64, END64)
            loop = code_at(0x1000D000, LOOP, b"")
            f, _keep = fprog(marked)
            assert libc.prctl(38, 1, 0, 0, 0) == 0
            struct.pack_into("<9Q", m, 0, first, 317, 1, 0, ctypes.addressof(f), 0, 0, 0, 1)
            for j, (_, narrow, nr, a) in enumerate(here, 1):
                struct.pack_into("<9Q", m, RECORD * j, call32 if narrow else call64, nr, *a, 0)
            at = ctypes.addressof(ctypes.c_char.from_buffer(m))
            ctypes.CFUNCTYPE(None, ctypes.c_void_p, ctypes.c_long)(loop)(at, len(here) + 1)

        m, status = in_child(run, RECORD * (len(here) + 1))
        r = [struct.unpack_from("<q", m, RECORD * j + 64)[0] for j in range(len(here) + 1)]
        assert os.WTERMSIG(status) == signal.SIGILL and r[0] == 0, f"the calls were not made: {status} {r[:3]}"
        results += r[1:]
    formula = translate(marked)
    wrong, reached = [], set()
    for j, (ip, narrow, nr, a) in enumerate(todo):
        host = -results[j]
        if narrow and host < 0:
            host &= 0xFFFFFFFF
        # The 32-bit entry has the lower halves and is made from elsewhere.
        vals = [(bpf.NR, nr), (bpf.ARCH, I386 if narrow else 0xC000003E), (bpf.IP, 0x10001000 if narrow else ip)]
        vals += [(x, v & 0xFFFFFFFF if narrow else v) for x, v in zip(bpf.ARGS, a)]
        ours = z3.simplify(z3.substitute(formula, [(x, z3.BitVecVal(v, x.size())) for x, v in vals])).as_long() & 0xFFFF
        reached.add(host)
        if host != ours or not 0 < host <= len(prog):
            wrong.append((ip, narrow, nr, a, host, ours))
    rets = {i + 1 for i, c in enumerate(prog) if c[0] == 0x06}
    return rets, reached, wrong, len(todo)


# The calls that Linux makes without asking any filter; table.txt says more.
UNASKED = {int(n): how for n, how in re.findall(r"(\d+)=(\w+)", re.search(r"^unasked (.*)", (Path(__file__).resolve().parent / "table.txt").read_text(), re.M)[1])}


def unasked():
    """Every number that is called although the filter refuses all: what the filters say does not hold for these."""
    out = {}
    refuse = [[0x06, 0, 0, 0x50000 | 4000]]
    for nr in [*range(2048), *range(0x40000000, 0x40000800), 0xFFFFFFFF]:
        def run(m):
            f, _keep = fprog(refuse)
            call, loop = code_at(0x10009000, CALL64, END64), code_at(0x1000D000, LOOP, b"")
            assert libc.prctl(38, 1, 0, 0, 0) == 0
            struct.pack_into("<9Q", m, 0, call, 317, 1, 0, ctypes.addressof(f), 0, 0, 0, 1)
            struct.pack_into("<9Q", m, RECORD, call, nr, *[0] * 6, 1)
            struct.pack_into("<9Q", m, 2 * RECORD, call, 39, *[0] * 6, 1)
            at = ctypes.addressof(ctypes.c_char.from_buffer(m))
            ctypes.CFUNCTYPE(None, ctypes.c_void_p, ctypes.c_long)(loop)(at, 3)
        m, status = in_child(run)
        installed, r, last = (struct.unpack_from("<q", m, RECORD * j + 64)[0] for j in range(3))
        assert installed == 0 and last in (-4000, 1), (nr, installed, last)
        if r != -4000:
            out[nr] = signal.Signals(os.WTERMSIG(status)).name if last == 1 else errno.errorcode.get(-r, r)
    return out


ANSWERS = {"allow": 0x7FFF0000, "log": 0x7FFC0000, "trace": 0x7FF00000, "notify": 0x7FC00000, "errno 5": 0x50005, "errno 6": 0x50006,
           "trap": 0x30000, "kill thread": 0, "kill process": 0x80000000, "unknown": 0x12340000}


def pairs(together):
    """Two filters, for all pairs of answers: the same must happen as with the one that wins alone."""
    def happens(first, second=None):
        # Older first. getppid does no harm if it is made.
        prog = lambda r: [(0x20, 0, 0, 0), (0x15, 0, 1, 110), (6, 0, 0, r), (6, 0, 0, 0x7FFF0000)]

        def run(m):
            os.dup2(os.open("/dev/null", os.O_WRONLY), 2)
            for r in (first, second):
                if r is not None:
                    install(prog(r))
            ctypes.set_errno(0)
            r = libc.syscall(110)
            struct.pack_into("<qq", m, 0, 1, r if r > 0 else -ctypes.get_errno())
        m, status = in_child(run)
        r = struct.unpack_from("<qq", m, 0)
        # How it ended counts only if the call itself ended it.
        return (r[0], "made" if r[1] > 0 else r[1], os.WTERMSIG(status) if not r[0] else 0)

    alone = {n: happens(r) for n, r in ANSWERS.items()}
    bad = []
    for a, old in ANSWERS.items():
        for b, new in ANSWERS.items():
            won = z3.simplify(together([bpf.bv(new), bpf.bv(old)])).as_long()
            want = alone[next(n for n, r in ANSWERS.items() if r == won)]
            if (got := happens(old, new)) != want:
                bad.append(f"{a} and then {b}: {got}, expected {want}")
    assert len(set(alone.values())) == 5, alone
    return bad, len(ANSWERS) ** 2


def main():
    got = json.loads(Path(sys.argv[1]).read_text())
    plant = "--plant" in sys.argv
    n = int(sys.argv[2]) if len(sys.argv) > 2 and not plant else 3000
    signal.signal(signal.SIGCHLD, signal.SIG_DFL)
    different = {}
    for t in got:
        for f in t["filters"]:
            # Filters that differ only in the number of their process are one.
            key = json.dumps([[*i[:3], "OWN" if i[3] == t["pid"] else i[3]] for i in f])
            different.setdefault(key, (t, f))
    bad = 0
    if plant:
        different = {k: v for k, v in different.items() if len(v[1]) < 230}

        def faulty(old, new):
            src = Path(bpf.__file__).read_text()
            assert src.count(old) == 1, old
            d = {"__name__": "faulty"}
            exec(compile(src.replace(old, new), "faulty", "exec"), d)
            return lambda prog: z3.substitute(d["answer"](prog), *[(d[k], getattr(bpf, k)) for k in ("NR", "ARCH", "IP")], *zip(d["ARGS"], bpf.ARGS)), d["together"]
        for what, old, new in [
            ("jumps changed over", "go(i + 1 + jt, (z3.And(cond, t)", "go(i + 1 + jt, (z3.And(cond, z3.Not(t))"),
            ("signed comparison", "0x20: z3.UGT(a, right)", "0x20: a > right"),
            ("greater for greater or equal", "0x30: z3.UGE(a, right)", "0x30: z3.UGT(a, right)"),
            ("halves of arguments changed over", "for h in (LOW, HIGH)", "for h in (HIGH, LOW)"),
            ("X and A changed over", "code == 0x07:\n            x = a", "code == 0x07:\n            a = x"),
        ]:
            tr, _ = faulty(old, new)
            found = sum(bool(compare(f, [t["places"].get("STOP", 0x10003000), t["places"].get("BACK", 0x10003000)], n, 1, tr)[2]) for t, f in different.values())
            bad += not found
            print(f"{'ok   ' if found else 'WRONG'} {what}: noticed with {found} of {len(different)} filters", flush=True)
        # As if Linux had just got these two, or as if they did something else.
        for what, known in ("a call that is not asked about and not in the table", {335: "SIGILL"}), ("one that ends in another way", {**UNASKED, 336: "EPERM"}):
            new = unasked().items() - known.items()
            bad += not new
            print(f"{'ok   ' if new else 'WRONG'} {what}: {dict(new) or 'not noticed'}")
        for what, old, new in [("the oldest wins", "(a & ACTION) < (r & ACTION)", "(a & ACTION) <= (r & ACTION)"), ("unsigned order", "(a & ACTION) < (r & ACTION)", "z3.ULT(a & ACTION, r & ACTION)")]:
            _, tg = faulty(old, new)
            found = pairs(tg)[0]
            bad += not found
            print(f"{'ok   ' if found else 'WRONG'} {what}: {found[0] if found else 'not noticed'}")
        return bad
    for i, (t, f) in enumerate(different.values()):
        places = [0x10003000]
        if t["places"]:
            places = [p + d for p in t["places"].values() for d in (0, 1, -1, 1 << 12, 1 << 32)] + [0x10003000]
        rets, reached, wrong, made = compare(f, places, n, i)
        # An answer that never came must be one that never can, as when two lists name the same call.
        dead, missed = [], []
        marked = bpf.answer([[0x06, 0, 0, i + 1] if c[0] == 0x06 else c for i, c in enumerate(f)])
        for m in sorted(rets - reached):
            s = z3.SolverFor("QF_BV")
            s.add(marked == m)
            (dead if s.check() == z3.unsat else missed).append(m)
        ok = not wrong and not missed
        bad += not ok
        print(f"{'ok   ' if ok else 'WRONG'} {t['process']} {t['thread']}, {len(f)} instructions: {made} calls, {len(rets & reached)} of {len(rets)} answers reached" + (f", {len(dead)} cannot be" if dead else "")
              + (f", not number {missed[:12]}" if missed else "") + (f"; {len(wrong)} differ, first {wrong[0]}" if wrong else ""), flush=True)
    u = unasked()
    ok = u.items() <= UNASKED.items()
    bad += not ok
    print(f"{'ok   ' if ok else 'WRONG'} calls that the host makes without asking a filter: {u or 'none'}")
    w, n = pairs(bpf.together)
    bad += bool(w)
    print(f"{'ok   ' if not w else 'WRONG'} which of two filters wins: {n} pairs of answers" + "".join(f"\n      {x}" for x in w))
    return bad


if __name__ == "__main__":
    sys.exit(bool(main()))
