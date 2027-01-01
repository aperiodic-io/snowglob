#!/usr/bin/env python3
"""A disk that stalls, and one that is full to the last block, under a server with 50 machines that also talk to the outside.

    packaging/disk.py SNOWGLOB [--store files|tree]        needs root, for a file system of its own that can be frozen

The disk holds the data of the server and the log of connections. Stalled, each write takes up to 5 seconds, for every process:
who needs no disk is answered all the same. Full, no connection is made that has no line in the log, which stops growing while commands
still have room, and machines can be read and deleted to the end. IMAGE is honoured. About two minutes.
"""
import argparse
import fcntl
import json
import os
import re
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
from pathlib import Path

root = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(root / "sdk/python/src"))
import snowglob as sdk  # noqa: E402

a = argparse.ArgumentParser()
a.add_argument("snowglob", type=os.path.abspath)
a.add_argument("--store", default="files")
a = a.parse_args()
if os.geteuid():
    sys.exit("disk: skipped, it needs root for a file system of its own")
bad = 0


def say(what, ok, more=""):
    global bad
    bad += not ok
    print(f"disk: {a.store:5} {what:77} {'ok' if ok else 'FAILED'} {more}", flush=True)


class Disk:
    """A file system in a file. While it stalls it is frozen, and thawed for a moment every 5 seconds."""

    def __init__(self, place, mib):
        self.at, self.file = f"{place}/disk", f"{place}/image"
        os.mkdir(self.at)
        os.chmod(place, 0o711)
        subprocess.run(["truncate", "-s", f"{mib}M", self.file], check=True)
        subprocess.run(["mkfs.ext4", "-q", "-m", "0", self.file], check=True)
        subprocess.run(["mount", "-o", "loop", self.file, self.at], check=True)
        self.fd, self.stop, self.t = os.open(self.at, os.O_RDONLY), threading.Event(), None

    def stall(self):
        def run():
            while not self.stop.is_set():
                fcntl.ioctl(self.fd, 0xC0045877, 0)  # FIFREEZE
                try:
                    self.stop.wait(5)
                finally:
                    fcntl.ioctl(self.fd, 0xC0045878, 0)  # FITHAW
                time.sleep(0.02)

        self.stop.clear()
        self.t = threading.Thread(target=run)
        self.t.start()

    def go_on(self):
        self.stop.set()
        if self.t:
            self.t.join()

    def fill(self, leave=0):
        """What another program does: takes all there is, but for `leave` bytes."""
        with open(f"{self.at}/other", "ab", buffering=0) as f:
            for n in (1 << 20, 4096, 1):
                try:
                    while self.free() >= leave + n and f.write(b"x" * n):
                        pass
                except OSError:
                    pass
            os.fsync(f.fileno())

    def free(self):
        s = os.statvfs(self.at)
        return s.f_bavail * s.f_frsize

    def close(self):
        self.go_on()
        os.close(self.fd)
        subprocess.run(["umount", self.at], check=True)


class Outside:
    """Somebody else's server: counts who came."""

    def __init__(self):
        self.l, self.names = socket.create_server(("127.0.0.1", 0), backlog=512), []
        self.port = self.l.getsockname()[1]
        self.rule = {"host": "a.example.com", "ports": [self.port], "plain": True}
        threading.Thread(target=self.run, daemon=True).start()

    def run(self):
        while True:
            c = self.l.accept()[0]
            self.names.append(c)
            c.close()


class Server:
    def __init__(self, data, *more):
        self.data, self.more, self.key = data, more, None

    def start(self):
        self.log = tempfile.TemporaryFile("w+")
        store = ["--store-mib", "400"] if a.store == "tree" else []
        self.p = subprocess.Popen([a.snowglob, "serve", "--image", os.environ.get("IMAGE", "python:3.12-alpine"), "--listen", "127.0.0.1:0", "--data", self.data,
                                   "--store", a.store, *store, *self.more], stdout=self.log, stderr=self.log)
        while not (m := re.search(r"listening on (\S+)", self.said())):
            if self.p.poll() is not None:
                sys.exit(self.said())
            time.sleep(0.05)
        self.url = m[1]
        while self.key is None:
            # An older server prints the first key in the log; this one writes it to a file of mode 0600 in the
            # data directory before the listening line; the loop also waits for it, which costs nothing.
            said = self.said()
            k = re.search(r"^API key: (\S+)", said, re.M)
            if k:
                self.key = k[1]
                break
            if "keys as before" in said:
                break
            try:
                with open(os.path.join(self.data, "initial-keys")) as f:
                    self.key = re.search(r"^API key: (\S+)", f.read(), re.M)[1]
            except (OSError, TypeError):
                if self.p.poll() is not None:
                    sys.exit(self.said())
                time.sleep(0.05)
        self.c = sdk.Snowglob(self.url, self.key, max_retries=0, timeout=120)
        while self.c.template("default").status == "building":
            time.sleep(0.1)

    def said(self):
        self.log.seek(0)
        return self.log.read()

    def stop(self, how=signal.SIGTERM):
        self.p.send_signal(how)
        self.p.wait(120)

    def noted(self):
        """Connections in the broker's log: those that were opened. A line that the full disk cut short stays, on a line of its own."""
        n = 0
        for f in Path(self.data + ".network").rglob("audit*"):
            for x in f.read_text().splitlines():
                try:
                    x = json.loads(x)
                except ValueError:
                    continue
                n += x.get("more", 1) if x["kind"] == "open" else 0
        return n


CALL = """import socket, sys
n = 0
for i in range(int(sys.argv[1])):
    try:
        socket.create_connection(('a.example.com', PORT), 60).close()
        n += 1
    except OSError as e:
        pass
print(n)
"""


def caller(s, o, name):
    m = s.c.machine(name, network={"allow": [o.rule]})
    m.write("/work/c.py", CALL.replace("PORT", str(o.port)))
    m.exec("python3 /work/c.py 1").check()
    return m


def all_of(n, f):
    """`f` for each number, at the same time: what it returns or raises, and how long it took."""
    out = [None] * n

    def one(i):
        t = time.time()
        try:
            r = f(i)
        except Exception as e:
            r = e
        out[i] = (r, time.time() - t)

    l = [threading.Thread(target=one, args=(i,)) for i in range(n)]
    [t.start() for t in l]
    return l, out


def stalled(s, disk, o):
    s.start()
    calls = [caller(s, o, f"out{i}") for i in range(3)]
    before = len(o.names)
    old = s.c.machine("old")
    old.exec("echo old > f").check()
    disk.stall()
    time.sleep(0.1)

    def use(i):
        if i < len(calls):
            return calls[i].exec("python3 /work/c.py 5", timeout=110).check().output
        m = s.c.machine(f"m{i}")
        m.exec(f"echo {i} > f", timeout=110).check()
        return m.exec("cat f", timeout=110).check().output

    threads, out = all_of(50, use)
    slow = {}

    def ask(name, f):
        t = time.time()
        f()
        slow[name] = max(slow.get(name, 0), time.time() - t)

    asked = 0
    while any(t.is_alive() for t in threads) and asked < 6000:
        ask("/healthz", lambda: urllib.request.urlopen(s.url + "/healthz", timeout=100).read())
        ask("the list of machines", s.c.machines)
        ask("one of them", lambda: s.c.info("old"))
        ask("a file of another", lambda: old.read("f"))
        asked += 1
        time.sleep(0.02)
    [t.join() for t in threads]
    disk.go_on()
    took = sorted(t for _, t in out)
    say("50 machines are made and used while each write takes 5 s", all(r == f"{i}\n" for i, (r, _) in enumerate(out) if i >= len(calls)),
        f"p50 {took[25]:.0f} s, longest {took[-1]:.0f} s " + str([r for r, _ in out if isinstance(r, Exception)][:2] or ""))
    # Without this nothing has been shown.
    say("  they did wait for it", took[0] > 2, f"shortest {took[0]:.1f} s")
    for name, t in slow.items():
        say(f"  {name} answers meanwhile", t < 1, f"{asked} times, at most {t * 1000:.0f} ms")
    say("  every connection that came about has a line", (n := s.noted()) == len(o.names), f"{n} noted, {len(o.names)} made, {len(o.names) - before} of them now")
    s.stop(signal.SIGKILL)
    s.start()
    lost = [i for i, (r, _) in enumerate(out) if i >= len(calls) and not isinstance(r, Exception) and s.c.attach(f"m{i}").read("f") != f"{i}\n".encode()]
    say("  and what was acknowledged is there after a kill", not lost, str(lost or ""))
    s.stop()


def full(s, disk, o):
    """First the log of connections has to stop, then commands, and deleting never."""
    s.start()
    m, late = caller(s, o, "out"), caller(s, o, "late")
    work = [s.c.machine(f"w{i}") for i in range(10)]
    done = [0] * len(work)
    size = os.statvfs(disk.at)
    size = size.f_blocks * size.f_frsize

    def commands(rounds):
        why = None
        for r in range(rounds):
            for i, w in enumerate(work):
                try:
                    w.exec(f"echo {done[i] + 1} > f").check()
                    done[i] += 1
                except sdk.SnowglobError as e:
                    why = why or e
        return why

    disk.fill(size * 75 // 1000)
    time.sleep(6)
    before = len(o.names)
    r = m.exec("python3 /work/c.py 20", timeout=100).check().output
    why = commands(20)
    say("with 7.5% free nothing connects any more", r == "0\n" and len(o.names) == before, f"{r.strip()} of 20")
    say("  and commands go on: their room is not the log's", min(done) == 20 and not why, f"{why or ''}")
    os.unlink(f"{disk.at}/other")
    time.sleep(6)
    # This one began before, and connects while the last block goes.
    n0, made0 = s.noted(), len(o.names)
    late.exec("python3 /work/c.py 100000 > /dev/null 2>&1 &").check()
    time.sleep(0.5)
    over = threading.Event()

    def fill():
        # Whatever becomes free is taken at once.
        while not over.wait(0.02):
            disk.fill()

    disk.fill()
    left = disk.free()
    t = threading.Thread(target=fill)
    t.start()
    try:
        time.sleep(3)
        why = commands(3)
        # The file of `tree` has its whole size from the start.
        ok = why is None if a.store == "tree" else isinstance(why, sdk.APIError) and why.status == 507
        say(f"the disk is full to the last block: commands {'go on in their file' if a.store == 'tree' else 'are refused with the reason'}", ok, f"{left} bytes were free; {why}")
        n, made = s.noted(), len(o.names)
        say("  no connection without a line in the log", n >= made and made > made0, f"{n - n0} noted, {made - made0} made")
        with urllib.request.urlopen(s.url + "/healthz", timeout=10) as h:
            say("  /healthz answers", h.status == 200)
        say("  files can be read", all(w.read("f") == f"{d}\n".encode() for w, d in zip(work, done)))
        gone = work.pop()
        done.pop()
        try:
            s.c.delete(gone.id)
            why = ""
        except sdk.SnowglobError as e:
            why = f"{e}\n{s.said()[-3000:]}"
        say("  and machines deleted", gone.id not in [x.session_id for x in s.c.machines()] and not why, why)
    finally:
        over.set()
        t.join()
    s.stop(signal.SIGKILL)
    # What a full disk leaves of a line ends with a block, so that not one byte more fits.
    n = s.noted()
    log = next(Path(s.data + ".network").rglob("audit.jsonl"))
    os.truncate(log, log.stat().st_size // 4096 * 4096)
    cut = n - s.noted()
    disk.fill()
    s.start()
    ids = [x.session_id for x in s.c.machines()]
    lost = [w.id for w, d in zip(work, done) if w.id not in ids or s.c.attach(w.id).read("f") != f"{d}\n".encode()]
    say("  killed and started on the full disk: what was acknowledged is there", not lost and gone.id not in ids, str(lost or ""))
    os.unlink(f"{disk.at}/other")
    t, ok = time.time(), False
    while not ok and time.time() < t + 30:
        try:
            ok = s.c.attach("out").exec("python3 /work/c.py 5").check().output == "5\n"
        except sdk.SnowglobError:
            pass
        time.sleep(0.2)
    say("  with room again, everything goes on", ok, f"after {time.time() - t:.1f} s")
    n, made = s.noted() + cut, len(o.names)
    say("  and the log has every connection", n >= made, f"{n} noted, {made} made")
    s.stop()


for test in (stalled, full):
    with tempfile.TemporaryDirectory() as d:
        disk, o = Disk(d, 4000), Outside()
        s = None
        try:
            rules = {"allow": [o.rule], "permit_host": [f"127.0.0.1:{o.port}"], "hosts": {"a.example.com": ["127.0.0.1"]},
                     "limits": {"rate": 1000, "burst": 1000}, "audit": {"again_ms": 0}}
            Path(f"{d}/rules.json").write_text(json.dumps(rules))
            s = Server(f"{disk.at}/data", "--network", f"{d}/rules.json", "--network-user", "65534")
            test(s, disk, o)
        except Exception as e:
            say(f"  and then {type(e).__name__}", False, f"{e}\n{s and s.said()[-3000:]}")
        finally:
            disk.go_on()
            if s and s.p.poll() is None:
                s.stop(signal.SIGKILL)
            time.sleep(1)
            disk.close()
print("disk:", "FAILED" if bad else "ok")
sys.exit(bool(bad))
