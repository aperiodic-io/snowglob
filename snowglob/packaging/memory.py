#!/usr/bin/env python3
"""One customer takes all the memory of a host, and another must notice nothing.

    packaging/memory.py SNOWGLOB [--multi] [--tenants 1] [--how fill|rewrite|files|processes] [--mib 1536] [--machines 50] [--each 96] [--seconds 40] [--times 1] [-- SERVER OPTIONS]

SNOWGLOB is the program. A control group of --mib stands for the host; making one needs root. An attacker copies one
machine many times, and each copy writes --each MiB that nobody else has: new memory, memory that it shared with the other copies
until then, files on its disk, or 60 processes that hardly have any memory and cost the host page tables. Beside it a neighbour with a key of its own
(with --multi: a tenant of its own) has a program that counts and answers small commands. Checked: every command of the neighbour is
answered within 1 s, and its program goes on; the server and the neighbour's processes live; whoever is refused is told why.
40 s, because after 30 s the copies, which ran and nobody looked at, are all stored at once (`late` in hub.rs): in 20 s their
storing held every slot for 7 s, and nobody saw. Then up to 70 s more for the answers of the copies that still wait for memory: one is
ended with the reason only after a minute; if none has answered by then, up to 120 s more for the first. That all of them get their
memory in the end, and none is refused, is right too. The control: the same without the limits, `-- --memory-reserve-mib 0
--tenant-mib 100000` (check.sh), must fail. IMAGE is honoured. Two minutes, four where the disk is slow.
--tenants N (with --multi) has N attackers, each a tenant of its own with its own process, attack at once, the --machines shared
among them: each process may have half of the host, so together they may ask for more than there is. The front splits the host
among them (crates/base-sched/src/split.rs), and starts no tenant for which there is no room: such an attacker is refused at its first
request, with the reason, and the attack goes on with the others. The control: `-- PK_NOSPLIT=1` in the environment, which must fail.
--times N does it N times and fails if one of them did: what goes wrong when much happens at the same moment does so in one run of four.
It writes up to 5 GB to TMPDIR and says so if they aren't there.
"""
import argparse
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "sdk/python/src"))
import snowglob as sdk  # noqa: E402

argv, more = sys.argv[1:], []
if "--" in argv:
    argv, more = argv[: argv.index("--")], argv[argv.index("--") + 1:]
a = argparse.ArgumentParser()
a.add_argument("snowglob", type=os.path.abspath)
a.add_argument("--multi", action="store_true")
a.add_argument("--how", choices=["fill", "rewrite", "files", "processes"], default="fill")
for n, v in [("--tenants", 1), ("--mib", 1536), ("--machines", 50), ("--each", 96), ("--seconds", 40), ("--times", 1)]:
    a.add_argument(n, type=int, default=v)
a = a.parse_args(argv)
if a.tenants > 1 and not a.multi:
    sys.exit("memory: --tenants needs --multi")
if a.times > 1:
    one = [sys.executable, sys.argv[0], *argv, "--times", "1", *(["--", *more] if more else [])]
    failed = sum(subprocess.run(one).returncode != 0 for _ in range(a.times))
    print(f"memory: {failed} of {a.times} runs failed")
    sys.exit(bool(failed))
if (free := shutil.disk_usage(tempfile.gettempdir()).free >> 30) < 5:
    sys.exit(f"memory: FAILED, nothing was tried: {tempfile.gettempdir()} has {free} GiB left, and this can write 5")
bad = 0


def say(what, ok, said=""):
    global bad
    bad += not ok
    print(f"memory: {('multi' if a.tenants == 1 else f'x{a.tenants:<4}') if a.multi else 'one  '} {a.how:7} {what:58} {'ok' if ok else 'FAILED'} {said}", flush=True)


class Group:
    """A control group, of either version."""

    def __init__(self, mib):
        two = os.path.exists("/sys/fs/cgroup/cgroup.controllers")
        self.d = Path("/sys/fs/cgroup" if two else "/sys/fs/cgroup/memory") / f"snowglob-memory-{os.getpid()}"
        self.d.mkdir()
        self.now = self.d / ("memory.current" if two else "memory.usage_in_bytes")
        (self.d / ("memory.max" if two else "memory.limit_in_bytes")).write_text(str(mib << 20))
        self.events = self.d / ("memory.events" if two else "memory.oom_control")

    def used(self):
        """Without copies of files on the disk, which Linux takes back when it needs room."""
        stat = dict(x.split() for x in (self.d / "memory.stat").read_text().splitlines())
        files = sum(int(stat.get("total_" + k) or stat[k]) for k in ("active_file", "inactive_file"))
        return (int(self.now.read_text()) - files) >> 20

    def swapped(self):
        """MiB of the group's memory that Linux wrote to swap at most (cgroup v2), or None where the kernel doesn't say."""
        try:
            return int((self.d / "memory.swap.peak").read_text()) >> 20
        except (OSError, ValueError):
            return None

    def kills(self):
        return int(re.search(r"^oom_kill (\d+)", self.events.read_text(), re.M)[1])

    def end(self):
        for _ in range(100):
            for p in (self.d / "cgroup.procs").read_text().split():
                try:
                    os.kill(int(p), signal.SIGKILL)
                except ProcessLookupError:
                    pass
            try:
                return self.d.rmdir()
            except OSError:
                time.sleep(0.05)


def stalls():
    """What Linux's pressure counters say so far, in µs: how long some task (or all) waited for the CPU, memory or the disk."""
    out = {}
    for r in ("cpu", "memory", "io"):
        try:
            for l in Path(f"/proc/pressure/{r}").read_text().splitlines():
                out[f"{r} {l.split()[0]}"] = int(l.rsplit("total=", 1)[1])
        except (OSError, IndexError, ValueError):
            pass
    return out


def slow(took, before, log, seen):
    """An answer that took long says what else waited meanwhile, so that a slow host can be told from a server that held it up."""
    after = stalls()
    waits = ", ".join(f"{k} {(after[k] - before.get(k, 0)) // 1000} ms" for k in after) or "no /proc/pressure"
    lines = [x for x in log.splitlines() if " ms for memory " in x]
    print(f"memory: an answer of the neighbour took {took * 1000:.0f} ms. Stalls of the host in it: {waits}; "
          f"lines on machines that stood still for memory: {len(lines) - seen}" + "".join(f"\nmemory:   {x[:200]}" for x in lines[seen:][-3:]), flush=True)
    return len(lines)


def key(data, tenant):
    more = ["--tenant", tenant] if a.multi else []
    return subprocess.run([a.snowglob, "keys", "add", tenant, "--data", data, *more], check=True, capture_output=True, text=True).stdout.split()[0]


def children(pid):
    """Not from /proc/PID/task/TID/children, which some kernels don't have."""
    for p in Path("/proc").glob("[0-9]*"):
        try:
            if (p / "stat").read_text().rsplit(") ", 1)[1].split()[1] == str(pid):
                yield p.name
        except OSError:
            pass  # it has ended


def order(pid):
    """Who Linux ends first: (value, name) of the server and of everything it started."""
    kids = Counter()
    todo = [pid]
    while todo:
        p = todo.pop()
        try:
            kids[int(Path(f"/proc/{p}/oom_score_adj").read_text()), Path(f"/proc/{p}/comm").read_text().strip()] += 1
            # Not from "children", which some kernels don't have.
            todo += children(p)
        except OSError:
            pass
    return kids


COUNT = "(i=0; while :; do i=$((i+1)); echo $i > /work/next; mv /work/next /work/count; sleep 0.05; done) > /dev/null 2>&1 &"
# Reading a byte in each 2 MiB takes no page of the guest's, but one of the host's for its table.
MANY = """cat > /work/many.py <<'X'
import ctypes, os, time
c = ctypes.CDLL(None)
c.mmap.restype = ctypes.c_void_p
c.mmap.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_long]
at = c.mmap(None, 1 << 30, 1, 0x4022, -1, 0)
for k in range(60):
    if os.fork() == 0:
        for i in range(512): ctypes.c_ubyte.from_address(at + (i << 21)).value
        time.sleep(1000)
print('full', flush=True)
time.sleep(1000)
X
python3 /work/many.py"""
FILL = {"processes": MANY, "files": f"head -c {a.each << 20} /dev/urandom > /work/big && echo full && sleep 60",
        # The program is there before the copy, and has its memory already. It says "full" as the others do, once it went through unharmed:
        # without a word, a command that did was taken for one refused without a reason (night run 53226787811, 8 times).
        "rewrite": "kill -USR1 $(cat /work/pid) && sleep 60 && echo full",
        "fill": "python3 -c \"import os,time\nb=[os.urandom(1<<20) for _ in range(%d)]\nprint('full',flush=True)\ntime.sleep(60)\"" % a.each}[a.how]
HOLD = f"""cat > /work/hold.py <<'X'
import os, signal
b = bytearray(os.urandom(1 << 20) * {a.each})
def again(*_):
    for i in range(0, len(b), 4096): b[i] ^= 1
signal.signal(signal.SIGUSR1, again)
open('/work/pid', 'w').write(str(os.getpid()))
while True: signal.pause()
X
python3 /work/hold.py > /dev/null 2>&1 &
while ! [ -s /work/pid ]; do sleep 0.05; done"""

group = Group(a.mib)
with tempfile.TemporaryDirectory() as data:
    log = tempfile.TemporaryFile("w+")

    def said():
        log.seek(0)
        return log.read()

    evil, good = [key(data, "evil" if a.tenants == 1 else f"evil{i}") for i in range(a.tenants)], key(data, "good")
    # No server yet has anything in the group's way: it joins before it starts.
    p = subprocess.Popen(["sh", "-c", 'echo $$ > "$0/cgroup.procs"; exec "$@"', group.d, a.snowglob, "serve", "--image", os.environ.get("IMAGE", "python:3.12-alpine"),
                          "--listen", "127.0.0.1:0", "--data", data, *(["--multi"] if a.multi else []), *more], stdout=log, stderr=log)
    try:
        while not (m := re.search(r"^listening on (\S+)", said(), re.M)):
            assert p.poll() is None, said()
            time.sleep(0.05)
        es, g = [sdk.Snowglob(m[1], k, max_retries=0) for k in evil], sdk.Snowglob(m[1], good, max_retries=0)
        # The neighbour is there first. A tenant for which the host has no room is refused at its first request, and told why.
        refused, admitted = [], []
        for c in (g, *es):
            try:
                while c.template("default").status == "building":
                    time.sleep(0.1)
                admitted.append(c)
            except sdk.ServerError as x:
                if c is g or "memory" not in str(x):
                    raise
                refused.append(re.sub(r"\d+", "N", str(x)))
        es = [e for e in es if e in admitted]
        if refused:
            print(f"memory: {len(refused)} of {len(evil)} attackers refused at the start: {Counter(refused).most_common(1)[0][0]}", flush=True)
        n = g.machine("neighbour")
        n.exec("echo mine > /work/f; " + COUNT).check()
        firsts = [e.machine("first") for e in es]
        for first in firsts:
            first.exec(HOLD if a.how == "rewrite" else "true").check()
        start, kids = group.used(), order(p.pid)

        why, wrote, over = Counter(), Counter(), threading.Event()

        def attack(i):
            first = firsts[i % len(firsts)]
            while not over.is_set():
                try:
                    with first.fork(1)[0] as f:
                        # Long enough for the minute after which one that waits for memory is ended (below).
                        r = f.exec(FILL, timeout=a.seconds + 70)
                        wrote[r.exit_code] += 1
                        why[re.sub(r"[\d.]+", "N", str(r.error or r.output))[:100]] += 1
                except Exception as x:  # refused, or the server is gone
                    why[type(x).__name__ + ": " + re.sub(r"[\d.]+", "N", str(x))[:110]] += 1
                    time.sleep(0.2)

        threads = [threading.Thread(target=attack, args=(i,), daemon=True) for i in range(a.machines)]
        [t.start() for t in threads]
        answers, slowest, wrong, counts, most, t0 = 0, 0, Counter(), [], 0, time.time()
        told, seen = 0, 0
        while time.time() - t0 < a.seconds:
            t, before = time.time(), stalls()
            try:
                r = n.exec("cat /work/f /work/count; python3 -c 'print(len(bytes(4<<20)))'", timeout=10)
                mine, count, size = (r.output.split() + ["", "", ""])[:3]
                if r.exit_code or mine != "mine" or size != str(4 << 20):
                    wrong[f"{r.exit_code} {r.error} {r.output!r}"[:140]] += 1
                counts.append(int(count or 0))
                answers += 1
            except Exception as x:
                wrong[f"{type(x).__name__}: {x}"[:140]] += 1
            took = time.time() - t
            if took > 0.5 and told < 5:
                told, seen = told + 1, slow(took, before, said(), seen)
            slowest, most = max(slowest, took), max(most, group.used())
            time.sleep(0.05)
        over.set()
        # A machine that waits for memory is ended with the reason only after a minute if nobody makes room (HTTP_API.md, "Memory"),
        # so the answers of the commands that still wait are part of the attack, though the neighbour is no longer measured.
        end = time.time() + 70
        for t in threads:
            t.join(max(0, end - time.time()))
        # Nothing has answered yet. Where the disk is slow (GitHub's runners, night runs 53126353459 and 53228490476: 0 of 50 in the 70 s),
        # a command that stood still for its minute and then went to a file to make room for others comes back later than that. The check
        # "told why" below judges nothing without an answer: wait for the first, two more such minutes at most, and say how long it took.
        if not why:
            t1 = time.time()
            while not why and time.time() - t1 < 120 and any(t.is_alive() for t in threads):
                time.sleep(0.5)
            print(f"memory:   no answer in the 70 s; the first came {time.time() - t1:.0f} s later" if why else "memory:   no answer in 190 s either",
                  flush=True)
        # Those that still wait are not judged: with 50 copies of 96 MiB in 1,536 MiB the later ones get their memory only after
        # the first are done, a minute each. The check below says how many it saw.
        waiting = sum(t.is_alive() for t in threads)
        alive = p.poll() is None
        print(f"memory: {start} MiB before, at most {most} of {a.mib}; Linux ended {group.kills()} processes; swapped at most {group.swapped()} MiB; "
              f"the neighbour: {answers} answers, slowest {slowest * 1000:.0f} ms", flush=True)
        for w, k in why.most_common(6):
            print(f"memory:   the attacker, {k} times: {w}")
        # Counted by the beginning of its reason, as reasons are cut at 100 characters: commands that ran and were ended because their tenant
        # had no more room. Not judged: with many tenants a tenant's part can be too small for one such command (docs/OPERATING.md).
        ended = sum(k for w, k in why.items() if "out of memory of this server" in w)
        print(f"memory:   the attacker's commands ended while they ran: {ended}")
        say("the server lives", alive)
        say("of several attackers, more than one was let in", len(es) > 1 or a.tenants == 1, f"{len(es)} of {a.tenants}")
        say("every command of the neighbour was right", not wrong, dict(wrong) or "")
        say("and there were enough of them to tell", answers > 20, answers)
        say("none took longer than 1 s", slowest < 1, f"{slowest:.1f} s")
        say("its program went on, and was never started again", len(counts) > 20 and counts == sorted(counts) and counts[-1] > counts[0] + 40, f"{counts[:1]}..{counts[-1:]}")
        say("Linux had to end nobody", group.kills() == 0, group.kills() or "")
        limit = int(more[more.index("--key-memory-mib") + 1]) if "--key-memory-mib" in more else 0
        if limit:
            # Beside it: 72 MiB of free pages that wait for the next machine, what our own lists needed at most, which the C library keeps,
            # the neighbour, and what comes between two looks. Without counting processes it is three times the limit.
            say(f"a key that may have {limit} MiB costs little more", most < start + limit * 3 // 2 + 72, f"{most - start} MiB")
        say("the attacker got as far as to need a limit", most > start + min(a.mib / 4, limit or a.mib) / 2, f"{most} MiB")
        # Machines that grow wait for memory and get it once others are done, so nobody need be refused at all: then all wrote.
        told = [w for w in why if w.strip() != "full"]
        judged = sum(why.values())
        say("whoever was refused or ended was told why", bool(why) and all("memory" in w.lower() for w in told),
            f"{judged} answers judged, {waiting} commands still waiting" + (f"; {dict(why)}" if told else ""))
        order_of = {c: v for v, c in kids}
        print("memory: oom_score_adj:", ", ".join(f"{c} {v}" for c, v in sorted(order_of.items(), key=lambda x: x[1])))
        say("Linux would end a guest's process before the server", max(v for v, _ in kids) > int(Path(f"/proc/{p.pid}/oom_score_adj").read_text()) if alive else False)
        if bad:
            print("".join(f"memory: log: {x}\n" for x in said().splitlines()[-12:]), end="")
    finally:
        group.end()
        p.wait()
print("memory:", "FAILED" if bad else "ok")
sys.exit(bool(bad))
