#!/usr/bin/env python3
"""The bad days of an operator, tried on a real server: the disk is full, a machine hangs, a backup is needed.

    packaging/trouble.py SNOWGLOB [--store files|tree] [--mib 400]        needs root, for a small disk of its own (tmpfs)

What docs/OPERATING.md promises for these days is checked here. IMAGE is honoured. About half a minute.
"""
import argparse
import json
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "sdk/python/src"))
import snowglob as sdk  # noqa: E402

a = argparse.ArgumentParser()
a.add_argument("snowglob", type=os.path.abspath)
a.add_argument("--store", default="files")
a.add_argument("--mib", type=int, default=700)
a = a.parse_args()
bad = 0


def say(what, ok, more=""):
    global bad
    bad += not ok
    print(f"trouble: {a.store:5} {what:62} {'ok' if ok else 'FAILED'} {more}", flush=True)


class Server:
    def __init__(self, data, *more):
        self.data, self.key, self.more = data, None, more

    def __enter__(self):
        self.log = tempfile.TemporaryFile("w+")
        more = ["--store-mib", str(4000 if self.more else a.mib // 2)] if a.store == "tree" else []
        self.p = subprocess.Popen([a.snowglob, "serve", "--image", os.environ.get("IMAGE", "python:3.12-alpine"), "--listen", "127.0.0.1:0", "--data", self.data,
                                   "--store", a.store, *more, *self.more], stdout=self.log, stderr=self.log)
        while not (m := re.search(r"listening on (\S+)", self.said())):
            if self.p.poll() is not None:
                raise RuntimeError(self.said())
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
                    raise RuntimeError(self.said())
                time.sleep(0.05)
        self.c = sdk.Snowglob(self.url, self.key, max_retries=0)
        while self.c.template("default").status == "building":
            time.sleep(0.1)
        return self

    def said(self):
        self.log.seek(0)
        return self.log.read()

    def __exit__(self, *_):
        self.stop()

    def stop(self, sig=signal.SIGTERM):
        if self.p.poll() is None:
            self.p.send_signal(sig)
        self.p.wait(60)

    def forget(self):
        """Its data goes when nobody asks for it any more: a store `tree` takes all its place at the start, and four of them need 16 GB."""
        shutil.rmtree(self.data)


def full_disk(s):
    """Machines write until nothing more is stored. What was acknowledged stays, and deleting makes room."""
    kept, refused = {}, None
    with s:
        first = s.c.machine("first")
        first.exec("echo first > f").check()
        for i in range(200):
            try:
                m = s.c.machine(f"m{i}")
                m.exec(f"head -c 16000000 /dev/urandom > big; sha256sum < big > sum; cat sum").check()
                kept[m.id] = m.exec("cat sum").output
            except sdk.SnowglobError as e:
                refused = e
                break
        say("a full disk is an error with a reason, not a crash", isinstance(refused, sdk.APIError) and refused.status == 507 and s.p.poll() is None, f"after {len(kept)} machines: {refused}")
        # Each command is stored before its answer is given, so there may be no room for one. Reading files needs none.
        say("  files of a machine can still be read", first.read("f") == b"first\n")
        # Much more at once than was held back, and the disk is full to the last block.
        for i in kept:
            s.c.delete(i)
        time.sleep(2.5)
        for i in range(9):
            try:
                s.c.machine(f"huge{i}").exec("head -c 150000000 /dev/urandom > big; sha256sum < big").check()
            except sdk.SnowglobError as e:
                print(f"      with {i} of 150 MB more: {e}")
                break
        for i in range(3):
            try:
                first.exec("head -c 90000000 /dev/urandom > big")
            except sdk.SnowglobError as e:
                pass
        s.stop(signal.SIGKILL)
        d = shutil.disk_usage(s.data)
        kept = {}
        print(f"      free at the kill: {d.free >> 20} of {d.total >> 20} MiB")
    try:
        with s:
            ids = [x.session_id for x in s.c.machines()]
            say("  killed and started on the full disk: nothing acknowledged lost", s.c.attach("first").read("f") == b"first\n" and "huge0" in ids, f"{len(ids)} machines")
            for x in s.c.machines():
                if x.session_id != "first":
                    s.c.delete(x.session_id)
            t = time.time()
            while True:
                try:
                    s.c.machine("again").exec("head -c 1000000 /dev/urandom > f").check()
                    break
                except sdk.SnowglobError as e:
                    if time.time() > t + 30:
                        raise e
                    time.sleep(0.2)
            say("  deleting machines makes room again", True, f"after {time.time() - t:.1f} s")
    except Exception as e:
        say("  start on the full disk, and go on after deleting", False, f"{type(e).__name__}: {e}\n{s.said()[-1500:]}")


def hung(s):
    """A machine that computes for ever, is full of processes or out of memory costs its own commands, no other one."""
    with s:
        m, other = s.c.machine("busy"), s.c.machine("other")
        t = time.time()
        r = m.exec("while :; do :; done", timeout=1)
        say("a command without an end stops at its time limit", r.exit_code == 124 and time.time() - t < 5)
        m.exec("for i in 1 2 3 4; do (while :; do :; done) & done", check=True)
        t = time.time()
        other.exec("true").check()
        say("  others answer while a machine computes for ever", time.time() - t < 2, f"in {(time.time() - t) * 1000:.0f} ms")
        busy = [x.session_id for x in s.c.machines()]
        r = m.exec("ps > /dev/null", timeout=20)
        say("  and it takes commands itself", r.exit_code == 0, r.error or "")
        r = m.exec("x=a; while :; do x=$x$x; done", timeout=20)
        say("out of memory ends the process, not the machine", r.exit_code != 0 and m.exec("echo here").output == "here\n", f"exit code {r.exit_code}")
        t = time.time()
        m.exec("f() { f | f & }; f", timeout=5)
        try:
            m.interrupt()
        except sdk.SnowglobError:
            pass
        ok = other.exec("echo x").output == "x\n"
        say("  a fork bomb does not reach others", ok, f"in {time.time() - t:.1f} s")
        t = time.time()
        m.delete()
        say("  and the machine can be deleted", "busy" not in [x.session_id for x in s.c.machines()] and "busy" in busy, f"in {(time.time() - t) * 1000:.0f} ms")


def budget(d):
    """The machines of one key have a limit together; pages that copies share count once, another key has its own, and a restart forgets nothing."""
    s = Server(f"{d}/budget", "--key-memory-mib", "300")
    fill = "python3 -c 'import os; open(\"/work/%s\", \"wb\").write(os.urandom(%d << 20))'"
    with s:
        r = subprocess.run([a.snowglob, "keys", "add", "other", "--data", s.data], check=True, capture_output=True, text=True)
        key = r.stdout.split()[0]
        other = sdk.Snowglob(s.url, key, max_retries=0)
        first = s.c.machine("first")
        first.exec(fill % ("big", 100)).check()
        copies = first.fork(20)
        say("20 copies of a machine with 100 MiB fit in 300 MiB", len(copies) == 20)
        why, n = None, 0
        for m in copies:
            try:
                r = m.exec(fill % ("own", 40))
                n += r.exit_code == 0
                why = why or r.error
            except sdk.SnowglobError as e:
                why = why or str(e)
        say("  the sixth that writes 40 MiB of its own is stopped, and told why", 3 <= n <= 5 and "300 MiB" in str(why), f"{n} wrote; {why}")
        o = other.machine("other")
        say("  another key is not concerned", o.exec(fill % ("big", 100)).exit_code == 0)

    def refused(c, name):
        try:
            c.machine(name)
        except sdk.APIError as e:
            return e.status == 507 and "300 MiB" in str(e)

    with s:
        other = sdk.Snowglob(s.url, key, max_retries=0)
        say("  after a restart it is the same", refused(s.c, "more") and other.machine("other2").exec("echo x").exit_code == 0)
        for x in s.c.machines():
            if x.session_id.startswith("first") or x.session_id in [m.id for m in copies]:
                s.c.delete(x.session_id)
        time.sleep(1.5)
        say("  deleting makes room", not refused(s.c, "again"))
    s.forget()


def visitors(d):
    """Anybody can get many keys for the demo. All of them together are one party when memory is shared out, not 30 against a customer."""
    s = Server(f"{d}/visitors", "--demo", "--console", "--tenant-mib", "1200")
    fill = "python3 -c 'import os; open(\"/work/f\", \"wb\").write(os.urandom(%d << 20))'"
    with s:
        mine = s.c.machine("mine")
        got = []
        for i in range(30):
            with urllib.request.urlopen(s.url + "/api/console/demo-token") as r:
                c = sdk.Snowglob(s.url, json.load(r)["token"], max_retries=0)
            try:
                m = c.machine(f"demo-{i}")
                for n in range(5, 60, 5):
                    if m.exec(fill % n).exit_code:
                        break
                    got.append(5)
            except sdk.SnowglobError:
                pass
        try:
            r = mine.exec(fill % 60)
            ok, why = r.exit_code == 0, r.error
        except sdk.SnowglobError as e:
            ok, why = False, e
        say("30 visitors take what they get, and a customer has room for a file of 60 MiB", ok and sum(got) > 200, f"visitors {sum(got)} MiB; {why or ''}")
    s.forget()


def connections(d):
    """A machine connects in a loop. The log of connections stays small, and its numbers are those that the other side counted."""
    got = [0]
    l = socket.create_server(("127.0.0.1", 0), backlog=128)

    def serve():
        while True:
            c = l.accept()[0]
            got[0] += 1
            c.close()

    threading.Thread(target=serve, daemon=True).start()
    port = l.getsockname()[1]
    os.chmod(d, 0o711)  # for the user of the process that connects
    rule = {"host": "a.example.com", "ports": [port], "plain": True}
    # The control has a line for each.
    for again in (60000, 0):
        rules = {"allow": [rule], "permit_host": [f"127.0.0.1:{port}"], "hosts": {"a.example.com": ["127.0.0.1"]},
                 "limits": {"rate": 1000, "burst": 1000}, "audit": {"again_ms": again}}
        with open(f"{d}/rules-{again}.json", "w") as f:
            json.dump(rules, f)
        s = Server(f"{d}/net-{again}", "--network", f.name, *(["--network-user", "65534"] if os.geteuid() == 0 else []))
        got[0] = 0
        with s:
            m = s.c.machine("loop", network={"allow": [rule]})
            r = m.exec(f'''python3 -c "
import socket
for i in range(400):
    socket.create_connection(('a.example.com', {port})).close()
"''', timeout=60)
            r.check()
        log = next(Path(s.data + ".network").rglob("audit.jsonl")).read_text()
        s.forget()
        lines = [json.loads(x) for x in log.splitlines()]
        opened = sum(x.get("more", 1) for x in lines if x["kind"] == "open")
        ok = opened == got[0] == 400 and (len(log) < 5000 if again else len(log) > 100000)
        say("400 connections in a loop are a few lines, and none is missing" if again else "  the control: a line for each", ok, f"{opened} noted, {got[0]} made, {len(log)} bytes")


def backup(s, place):
    """A copy of the directory of a stopped server is a backup; put back, it is that moment."""
    with s:
        s.c.machine("b").exec("echo old > /work/f").check()
    shutil.copytree(s.data, place)
    with s:
        s.c.attach("b").exec("echo new > /work/f").check()
        s.c.machine("later")
    shutil.rmtree(s.data)
    # What the text says may be left out or deleted.
    shutil.rmtree(place + "/blobs")
    if os.path.exists(place + "/wal-reserve"):
        os.remove(place + "/wal-reserve")
    shutil.move(place, s.data)
    with s:
        ids = [x.session_id for x in s.c.machines()]
        say("a backup, put back, is the moment it was made", s.c.attach("b").exec("cat /work/f").output == "old\n" and "later" not in ids)


top = tempfile.mkdtemp()
try:
    subprocess.run(["mount", "-t", "tmpfs", "-o", f"size={a.mib}m", "snowglob-try", top], check=True)
    small = Server(top + "/data")
    full_disk(small)
finally:
    subprocess.run(["umount", top])
    os.rmdir(top)
with tempfile.TemporaryDirectory() as d:
    s = Server(d + "/data")
    backup(s, d + "/backup")
    hung(s)
    budget(d)
    visitors(d)
    connections(d)
print("trouble:", "FAILED" if bad else "ok")
sys.exit(bool(bad))
