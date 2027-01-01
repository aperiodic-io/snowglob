#!/usr/bin/env python3
"""Machines that talk to the outside, on a real server, with a disk that is full for one of them or stalls.

    packaging/outside.py SNOWGLOB [--store files|tree]        needs gcc, for the disk that stalls

What docs/NETWORK.md promises: nothing is said to the outside before the state that led to it is stored, a connection whose
state never was is cut, and one machine's wait for the disk is nobody else's. IMAGE is honoured. About a minute.
"""
import argparse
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
from pathlib import Path

root = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(root / "sdk/python/src"))
import snowglob as sdk  # noqa: E402

a = argparse.ArgumentParser()
a.add_argument("snowglob", type=os.path.abspath)
a.add_argument("--store", default="files")
a = a.parse_args()
bad = 0


def say(what, ok, more=""):
    global bad
    bad += not ok
    print(f"outside: {a.store:5} {what:66} {'ok' if ok else 'FAILED'} {more}", flush=True)


def wait(f, seconds):
    end = time.time() + seconds
    while not f() and time.time() < end:
        time.sleep(0.01)
    return f()


class Outside:
    """Somebody else's server: what each connection brought, and how it ended."""

    def __init__(self):
        self.l = socket.create_server(("127.0.0.1", 0), backlog=128)
        self.port, self.seen = self.l.getsockname()[1], {}
        threading.Thread(target=self.accept, daemon=True).start()
        self.rule = {"host": "a.example.com", "ports": [self.port], "plain": True}

    def accept(self):
        while True:
            threading.Thread(target=self.read, args=(self.l.accept()[0],), daemon=True).start()

    def read(self, c):
        """The first word is the name of the one who calls."""
        name = c.recv(100).decode().strip()
        e = self.seen[name] = {"got": "", "end": None}
        try:
            while b := c.recv(65536):
                e["got"] += b.decode()
            e["end"] = "closed"
        except ConnectionResetError:
            e["end"] = "reset"
        e["at"] = time.time()

    def operator(self, d):
        with open(f"{d}/rules.json", "w") as f:
            json.dump({"allow": [self.rule], "permit_host": [f"127.0.0.1:{self.port}"], "hosts": {"a.example.com": ["127.0.0.1"]}}, f)
        return ["--network", f.name, *(["--network-user", "65534"] if os.geteuid() == 0 else [])]


class Disk:
    """Flushes that take long, by a library that is loaded before the C library."""

    def __init__(self, d):
        self.lib, self.table = d + "/fail.so", d + "/fail.table"
        subprocess.run(["gcc", "-O2", "-shared", "-fPIC", "-o", self.lib, root / "crates/base-server/tests/fail/fail.c", "-ldl"], check=True)
        Path(self.table).write_bytes(bytes(4096))
        self.env = {"LD_PRELOAD": self.lib, "SNOWGLOB_FAIL": self.table}

    def stall(self, ms):
        with open(self.table, "r+b") as f:
            f.seek(31 * 4)
            f.write(ms.to_bytes(4, "little"))


class Server:
    def __init__(self, data, *more, env):
        store = ["--store-mib", "4000"] if a.store == "tree" else []
        self.log = tempfile.TemporaryFile("w+")
        self.p = subprocess.Popen([a.snowglob, "serve", "--image", os.environ.get("IMAGE", "python:3.12-alpine"), "--listen", "127.0.0.1:0", "--data", data,
                                   "--store", a.store, *store, *more], stdout=self.log, stderr=self.log, env={**os.environ, **env})
        while not (m := re.search(r"listening on (\S+)", self.said())):
            if self.p.poll() is not None:
                sys.exit(self.said())
            time.sleep(0.05)
        key = None
        while key is None:
            # An older server prints the first key in the log; this one writes it to a file of mode 0600 in the
            # data directory before the listening line; the loop also waits for it, which costs nothing.
            said = self.said()
            k = re.search(r"^API key: (\S+)", said, re.M)
            if k:
                key = k[1]
                break
            if "keys as before" in said:
                break
            try:
                with open(os.path.join(data, "initial-keys")) as f:
                    key = re.search(r"^API key: (\S+)", f.read(), re.M)[1]
            except (OSError, TypeError):
                if self.p.poll() is not None:
                    sys.exit(self.said())
                time.sleep(0.05)
        self.c = sdk.Snowglob(m[1], key, max_retries=0)
        while self.c.template("default").status == "building":
            time.sleep(0.1)

    def said(self):
        self.log.seek(0)
        return self.log.read()


CALL = """import os, socket, sys, time
s = socket.create_connection(('a.example.com', PORT))
s.sendall(b'NAME')
time.sleep(.3)
"""


def machine(s, o, name, then):
    """A machine with a program that calls and says its name; and then?"""
    m = s.c.machine(name, network={"allow": [o.rule]})
    m.write("/work/c.py", CALL.replace("PORT", str(o.port)).replace("NAME", name) + then)
    return m


def not_stored(s, o, disk):
    m = machine(s, o, "big", "s.sendall(b'small')\ntime.sleep(1)\nopen('/work/big', 'wb').write(os.urandom(60 << 20))\ns.sendall(b' and big')\ns.close()\n")
    kept = []
    run = threading.Thread(target=lambda: kept.append(try_(lambda: m.exec("python3 /work/c.py", timeout=30))))
    run.start()
    wait(lambda: o.seen.get("big", {}).get("got") == "small", 10)
    # It closes while the disk is still busy, so the end is in line behind what must not be said.
    disk.stall(1500)
    run.join()
    disk.stall(0)
    wait(lambda: o.seen["big"]["end"], 5)
    e = o.seen["big"]
    say("a state too big to be stored: what it says is not said, but cut", e["got"] == "small" and e["end"] == "reset", f"{e['got']!r}, {e['end']}")
    say("  and it was too big", kept == [False])


def renewed(s, o, d):
    """The operator changes the rules, and the broker starts again: server, broker and new machines go by the same ones."""
    reach = f"python3 -c \"import socket; socket.create_connection(('b.example.com', {o.port})).sendall(b'%s')\""
    b = {**o.rule, "host": "b.example.com"}
    old = s.c.machine("old", network={"allow": [o.rule, b]})
    say("a name that the rules don't have is not found", old.exec(reach % "no").exit_code != 0)
    rules = json.loads(Path(f"{d}/rules.json").read_text())
    key = Path(f"{d}/secret")
    key.touch(0o600)
    key.write_text("sk-only-for-this-test")
    rules["allow"].append(b)
    rules["hosts"]["b.example.com"] = ["127.0.0.1"]
    rules["secrets"] = [{"name": "k", "host": "c.example.com", "file": str(key)}]
    Path(f"{d}/rules.json").write_text(json.dumps(rules))
    state = Path(f"{d}/data.network")
    for f in ("ca.key", "ca.crt"):
        (state / f).unlink()

    def brokers():
        for p in Path("/proc").glob("[0-9]*"):
            try:
                line = (p / "cmdline").read_bytes()
            except OSError:
                continue
            if str(state).encode() in line and b"\0launch\0" not in line and b"net-broker" in line:
                yield int(p.name)

    first = list(brokers())
    os.kill(first[0], signal.SIGKILL)
    wait(lambda: (n := list(brokers())) and n != first and (state / "ca.crt").exists(), 10)
    time.sleep(1)
    r = old.exec(reach % "new")
    say("after a new start of the broker its new rules hold in the server too", r.exit_code == 0, r.output[-200:])
    try:
        pem = s.c.machine("new", network={"allow": [o.rule], "secrets": ["k"]}).exec("cat /etc/ssl/certs/snowglob.pem").output
    except sdk.SnowglobError as e:
        pem = str(e)
    say("  and new machines trust its new certificate", (state / "ca.crt").read_text().strip() in pem, pem[-200:] if "BEGIN" not in pem else "")


def own_port(s, o, d):
    """A service of this host is opened by its address and port. snowglob's own port never is, whichever way it is started."""
    say("the start says what the rules open on this host", f"the rules open 127.0.0.1:{o.port} on this host" in s.said())
    with socket.create_server(("127.0.0.1", 0)) as x:
        port = x.getsockname()[1]
    Path(f"{d}/own").mkdir()
    rules = f"{d}/own/local.json"
    Path(rules).write_text(json.dumps({"allow": [], "permit_host": [f"127.0.0.1:{port}"]}))
    user = ["--network-user", "65534"] if os.geteuid() == 0 else []
    for more in (["--network", rules], ["--multi", "--network", f"{d}/own"]):
        for at, starts in ((port, False), (port ^ 1, True)):
            command = [a.snowglob, "serve", "--image", os.environ.get("IMAGE", "python:3.12-alpine"), "--listen", f"127.0.0.1:{at}",
                       "--data", f"{d}/own-{at}-{len(more)}", *more, *user]
            with tempfile.TemporaryFile("w+") as log, subprocess.Popen(command, stdout=log, stderr=log) as p:
                def said():
                    log.seek(0)
                    return log.read()

                wait(lambda: "where snowglob itself listens" in said() or "on this host" in said() or p.poll() is not None, 15)
                time.sleep(0.3)
                p.terminate()
                p.wait(60)
                t = said()
            ok = ("where snowglob itself listens" in t) != starts and ("the rules open" in t) == starts
            say("  another port may be opened" if starts else f"rules that open snowglob's own port are refused{' with --multi' if len(more) > 2 else ''}", ok, "" if ok else t[-600:])


def try_(f):
    try:
        f()
        return True
    except sdk.SnowglobError:
        return False


def stalled(s, o, disk):
    x = machine(s, o, "x", "time.sleep(1000)\n")
    y = machine(s, o, "y", "while not os.path.exists('/work/go'): time.sleep(.01)\ns.sendall(b'later')\ntime.sleep(1000)\n")
    for m in (x, y):
        m.exec("python3 /work/c.py >/dev/null 2>&1 &").check()
    wait(lambda: {"x", "y"} <= o.seen.keys(), 10)
    time.sleep(1)
    disk.stall(5000)
    go = threading.Thread(target=lambda: y.exec("touch /work/go", timeout=60), daemon=True)
    go.start()
    time.sleep(1)
    t = time.time()
    threading.Thread(target=x.undo, daemon=True).start()
    wait(lambda: o.seen["x"]["end"], 15)
    e, still = o.seen["x"], o.seen["y"]["got"]
    say("the disk stalls: another machine's connection is cut at once", e["end"] == "reset" and e["at"] - t < 1, f"{e.get('at', 0) - t:.2f} s, {e['end']}")
    say("  and what waits for the disk has not been said", still == "", repr(still))
    disk.stall(0)
    say("  but is, when it is stored", wait(lambda: o.seen["y"]["got"] == "later", 15), repr(o.seen["y"]["got"]))


with tempfile.TemporaryDirectory() as d:
    os.chmod(d, 0o711)  # for the user of the process that connects
    o, disk = Outside(), Disk(d)
    s = Server(d + "/data", *o.operator(d), "--session-stored-mib", "40", env=disk.env)
    try:
        own_port(s, o, d)
        not_stored(s, o, disk)
        stalled(s, o, disk)
        renewed(s, o, d)
    except Exception:
        print(s.said()[-3000:])
        raise
    finally:
        disk.stall(0)
        s.p.terminate()
        s.p.wait(60)
print("outside:", "FAILED" if bad else "ok")
sys.exit(bool(bad))
