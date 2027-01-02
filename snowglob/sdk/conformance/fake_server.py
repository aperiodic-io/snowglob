"""Reference implementation of docs/HTTP_API.md, to test clients and the conformance suite.

    python3 fake_server.py [--port N] [--key KEY] [--rps N] [--in-flight N] [--demo] [--today [--strict]]

NOT A SANDBOX. It runs the commands it is given on this computer, as you. It therefore only listens on
127.0.0.1 and wants a key. A machine is a directory; a snapshot is a copy of it. Paths starting with
/work in commands are rewritten to that directory. Needs Linux, sh and python3; no packages.
It includes what docs/HTTP_API.md calls planned; --today leaves that out, except that with --strict
unknown fields are refused.
"""
from __future__ import annotations

import argparse
import json
import os
import random
import re
import secrets
import select
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlsplit

MAX_FILE, MAX_BODY, MAX_OUTPUT = 1 << 20, 8 << 20, 8 << 20
NAME = re.compile(r"(?!\.)[A-Za-z0-9._-]{1,64}")
FEATURES = ["checkpoints", "delete_branch", "fork_history", "expiry", "list_prefix", "key_prefix", "strict_fields", "fresh"]
COMMAND = "timeout_ms env +label"
# What the body of each request may contain: a dot for what is inside an object, a plus for what is planned.
FIELDS = {op: set(names.split()) for op, names in {
    "POST /v1/sessions": "session_id template env +expires_after_s",
    "POST /v1/sessions/*/fork": "session_id branch exact count +history +expires_after_s +fresh",
    "POST /v1/sessions/*/exec": f"command {COMMAND}",
    "POST /v1/sessions/*/exec/stream": f"command {COMMAND}",
    "POST /v1/sessions/*/rpc": f"code payload create_if_missing ephemeral hot_grace_ms template {COMMAND}",
    "POST /v1/sessions/*/branch": "name",
    "POST /v1/sessions/*/checkout": "name +fresh",
    "POST /v1/sessions/*/undo": "+to +fresh",
    "POST /v1/sessions/*/interrupt": "",
    "POST /v1/sessions/*/park": "",
    "PUT /v1/sessions/*/services/*": "sleep_through_timers",
    "POST /v1/templates": "name image size_mib auth auth.username auth.password force_rebuild samples",
    "POST /api/console/templates": "name image size_mib auth auth.username auth.password force_rebuild samples",
    "POST /api/console/login": "token",
    "POST /api/console/logout": "",
    "POST /api/console/keys": "label +session_prefix",
    "POST /api/console/playground": "code session_id",
    "POST /api/console/burst": "count",
}.items()}
WRAP = 'trap \'env -0 >"$SNOWGLOB_SIDE/env"; pwd >"$SNOWGLOB_SIDE/cwd"\' EXIT; eval "$1"'
RPC = r"""
import json, os, sys
q = json.load(open(os.environ.pop("SNOWGLOB_RPC")))
def go():
    space = {"__name__": "__main__"}
    if q.get("code") is not None:
        exec(compile(q["code"], "<rpc>", "exec"), space)
        if callable(space.get("handler")):
            open(os.environ["SNOWGLOB_SIDE"] + "/handler", "w").close()
        return
    code = q["handler"] if q["handler"] is not None else open(q["work"] + "/handler.py").read()
    space["__name__"] = "handler"
    exec(compile(code, "handler.py", "exec"), space)
    r = space["handler"](q["payload"])
    if r is not None:
        print(r if isinstance(r, str) else json.dumps(r))
try:
    go()
except KeyboardInterrupt:
    sys.exit(130)
"""


class Fail(Exception):
    def __init__(self, status: int, message: str, retry: int = 1) -> None:
        self.status, self.message, self.retry = status, message, retry


class State:
    """What branch, checkout and undo save and restore. `dir` is a private copy of /work."""

    def __init__(self, dir: str, cwd: str, env: dict, handler: str | None = None) -> None:
        self.dir, self.cwd, self.env, self.handler = dir, cwd, env, handler
        self.step: dict = {}  # in the undo history: id, op, label, at_unix_ms


class Machine:
    def __init__(self, srv: "Fake", id: str, template: str, env: dict, expires: int | None = None) -> None:
        self.expires, self.steps = expires, 0
        self.srv, self.id, self.template = srv, id, template
        self.root = tempfile.mkdtemp(prefix="m-", dir=srv.dir)
        self.work, self.side = f"{self.root}/work", f"{self.root}/side"
        os.mkdir(self.work)
        os.mkdir(self.side)
        base = {"PATH": os.environ.get("PATH", "/usr/bin:/bin"), "HOME": self.work, "LANG": "C.UTF-8"}
        self.s = State(self.work, "/work", {**base, **env})
        self.history: list[State] = []
        self.branches: dict[str, State] = {}
        self.turn = threading.RLock()  # one operation at a time
        self.proc: subprocess.Popen | None = None
        self.parked = self.deleted = False
        self.born = self.used = time.time()
        self.epoch = self.snaps = 0
        self.wakes: dict[int, int] = {}

    # /work here and there
    def host(self, p: str) -> str:
        return self.work + p[5:] if p == "/work" or p.startswith("/work/") else p

    def guest(self, p: str) -> str:
        return "/work" + p[len(self.work):] if p == self.work or p.startswith(self.work + "/") else p

    def save(self) -> State:
        self.snaps += 1
        d = f"{self.root}/snap{self.snaps}"
        shutil.copytree(self.work, d, symlinks=True)
        return State(d, self.s.cwd, dict(self.s.env), self.s.handler)

    def adopt(self, s: State) -> State:
        """A copy of another machine's saved state."""
        self.snaps += 1
        d = f"{self.root}/snap{self.snaps}"
        shutil.copytree(s.dir, d, symlinks=True)
        new = State(d, s.cwd, dict(s.env), s.handler)
        new.step = dict(s.step)
        return new

    def push(self, op: str, label: str) -> int:
        s = self.save()
        self.steps += 1
        s.step = {"id": self.steps, "op": op, "label": label[:80], "at_unix_ms": int(time.time() * 1000)}
        self.history.append(s)
        for old in self.history[:-64]:
            shutil.rmtree(old.dir, ignore_errors=True)
        del self.history[:-64]
        return self.steps

    def expired(self) -> bool:
        return self.expires is not None and self.proc is None and time.time() - self.used > self.expires

    def restore(self, s: State) -> None:
        self.kill()
        shutil.rmtree(self.work, ignore_errors=True)
        shutil.copytree(s.dir, self.work, symlinks=True)
        self.s = State(self.work, s.cwd, dict(s.env), s.handler)

    def pids(self) -> list[int]:
        """Processes started for this machine, found by a variable in their environment."""
        mark, out = f"SNOWGLOB_SIDE={self.side}\0".encode(), []
        for p in filter(str.isdigit, os.listdir("/proc")):
            try:
                if mark in Path(f"/proc/{p}/environ").read_bytes():
                    out.append(int(p))
            except OSError:
                pass
        return out

    def kill(self, pids: list[int] | None = None) -> None:
        for p in self.pids() if pids is None else pids:
            try:
                os.kill(p, signal.SIGKILL)
            except ProcessLookupError:
                pass

    def services(self) -> dict[int, list[int]]:
        inodes = {}
        for f in ("/proc/net/tcp", "/proc/net/tcp6"):
            for line in Path(f).read_text().splitlines()[1:] if os.path.exists(f) else []:
                w = line.split()
                if w[3] == "0A":
                    inodes[f"socket:[{w[9]}]"] = int(w[1].rsplit(":", 1)[1], 16)
        out: dict[int, list[int]] = {}
        for p in self.pids():
            try:
                for fd in os.listdir(f"/proc/{p}/fd"):
                    port = inodes.get(os.readlink(f"/proc/{p}/fd/{fd}"))
                    if port and p not in out.setdefault(port, []):
                        out[port].append(p)
            except OSError:
                pass
        return out

    def check(self) -> None:
        if self.deleted:
            raise Fail(404, "session was deleted")

    def run(self, argv: list[str], env: dict, extra: dict, timeout_ms: int, emit, t0: float,
            op: str, label: str) -> dict:
        """Run to completion. `emit(kind, text)` returns False once its client has gone."""
        with self.turn:
            self.check()
            step = self.push(op, label)
            self.parked, self.used = False, time.time()
            self.epoch += 1
            for n in os.listdir(self.side):
                os.unlink(f"{self.side}/{n}")
            full = {**self.s.env, **env, "SNOWGLOB_SIDE": self.side, **extra}
            t1 = time.monotonic_ns()
            split = emit is not None
            cwd = self.host(self.s.cwd)
            p = subprocess.Popen(argv, cwd=cwd if os.path.isdir(cwd) else "/", env=full, stdin=subprocess.DEVNULL,
                                 stdout=subprocess.PIPE, stderr=subprocess.PIPE if split else subprocess.STDOUT,
                                 start_new_session=True)
            self.proc = p
            out, error, code = self.pump(p, timeout_ms, emit)
            t2 = time.monotonic_ns()
            self.proc = None
            self.used = time.time()
            self.check()
            self.learn(env)
            ns = {"summon_ns": t1 - int(t0 * 1e9), "exec_ns": t2 - t1, "vanish_ns": 1000, "wal_sync_ns": 0}
            us = {k[:-2] + "us": v // 1000 for k, v in ns.items()}
            text = out.replace(self.work.encode(), b"/work").decode("utf-8", "replace")
            res = {"exit_code": code, "output": text, **us, **ns, "activation_epoch": self.epoch,
                   "disk_delta_kib": 0, "ram_delta_kib": 0, "transition": "asleep->running->asleep",
                   "mode_label": "asleep", "icount": 1}
            r = {"ok": error is None, "session_id": self.id, "cwd": self.s.cwd, "result": res}
            if self.srv.planned:
                r["checkpoint"] = step
            return {**r, "error": error} if error else r

    def pump(self, p: subprocess.Popen, timeout_ms: int, emit) -> tuple[bytes, str | None, int]:
        deadline, out, error, code = time.monotonic() + timeout_ms / 1000, bytearray(), None, None
        names = {p.stdout.fileno(): "stdout"}
        if p.stderr:
            names[p.stderr.fileno()] = "stderr"
        held = dict.fromkeys(names, b"")
        gone = False
        while True:
            done = p.poll() is not None
            ready = select.select(list(names), [], [], 0 if done else 0.02)[0]
            for fd in ready:
                b = os.read(fd, 65536)
                if not b:
                    del names[fd]
                elif emit is None:
                    out += b[: MAX_OUTPUT - len(out)]
                elif not gone:
                    b, cut = held[fd] + b, 0
                    try:
                        b.decode()
                    except UnicodeDecodeError as e:  # hold back an unfinished character
                        cut = len(b) - e.start if e.reason == "unexpected end of data" else 0
                    held[fd] = b[len(b) - cut:]
                    text = b[: len(b) - cut].replace(self.work.encode(), b"/work").decode("utf-8", "replace")
                    gone = bool(text) and not emit(names[fd], text)
            if done and not ready:
                break
            if time.monotonic() > deadline and error is None and not done:
                error, code = f"command timed out after {timeout_ms} ms", 124
            if (error or gone) and not done:
                os.killpg(p.pid, signal.SIGKILL)
        for fd, b in held.items():
            if b and emit and not gone:
                emit(names.get(fd, "stdout"), b.decode("utf-8", "replace"))
        for f in (p.stdout, p.stderr):
            if f:
                f.close()
        rc = p.returncode
        return bytes(out), error, code if code is not None else rc if rc >= 0 else 128 - rc

    def learn(self, call_env: dict) -> None:
        try:
            cwd = Path(f"{self.side}/cwd").read_text().rstrip("\n")
            pairs = [kv.split("=", 1) for kv in Path(f"{self.side}/env").read_text(errors="replace").split("\0") if "=" in kv]
        except OSError:
            return
        new = {k: v for k, v in pairs if k not in ("_", "PWD", "OLDPWD", "SHLVL", "SNOWGLOB_SIDE")}
        for k, v in call_env.items():
            if new.get(k) == v:
                new.pop(k)
                if k in self.s.env:
                    new[k] = self.s.env[k]
        self.s.cwd, self.s.env = self.guest(cwd), new

    def localize(self, text: str) -> str:
        return re.sub(r"(?<![\w./-])/work(?![\w-])", self.work, text)

    def exec(self, b: dict, emit, t0: float) -> dict:
        return self.run(["sh", "-c", WRAP, "sh", self.localize(b["command"])], b["env"], {}, b["timeout_ms"], emit, t0,
                        "exec", b["label"] or b["command"])

    def rpc(self, b: dict, t0: float) -> dict:
        code = b["code"] and self.localize(b["code"])
        q = {"code": code, "payload": b["payload"], "handler": self.s.handler, "work": self.work}
        fd, path = tempfile.mkstemp(dir=self.root)
        with open(fd, "w") as f:
            json.dump(q, f)
        arg, argv = {"SNOWGLOB_RPC": path}, [sys.executable, "-c", RPC]
        r = self.run(argv, b["env"], arg, b["timeout_ms"], None, t0, "rpc", b["label"] or b["code"] or b["payload"] or "")
        if b["code"] is not None and os.path.exists(f"{self.side}/handler"):
            self.s.handler = code
        return r

    def interrupt(self) -> bool:
        p = self.proc
        if p is None or p.poll() is not None:
            return False

        def signal_group(s: int) -> None:
            try:
                if p.poll() is None:
                    os.killpg(p.pid, s)
            except ProcessLookupError:
                pass

        signal_group(signal.SIGINT)
        threading.Timer(2, signal_group, [signal.SIGKILL]).start()
        return True

    def mode(self) -> str:
        return "running" if self.proc else "parked" if self.parked else "asleep"

    def delete(self) -> None:
        self.deleted = True
        self.kill()
        with self.turn:
            shutil.rmtree(self.root, ignore_errors=True)

    def info(self) -> dict:
        now = time.time()
        extra = {"expires_after_s": self.expires} if self.srv.planned else {}
        return {**extra, "session_id": self.id, "template": self.template, "cwd": self.s.cwd, "mode": self.mode(),
                "age_s": int(now - self.born), "idle_secs": int(now - self.used), "snapshot_ram_kib": 0,
                "ram_delta_kib": 0, "disk_delta_kib": 0}


class Key:
    def __init__(self, label: str, rps: float, burst: float, in_flight: int, expires: float | None = None,
                 prefix: str | None = None) -> None:
        self.prefix = prefix  # of the sessions it may use
        self.secret, self.id = f"sg_{secrets.token_hex(24)}", f"key_{secrets.token_hex(6)}"
        self.label, self.rps, self.burst, self.in_flight, self.expires = label, rps, burst, in_flight, expires
        self.admin = False
        self.active, self.flying, self.level, self.at = True, 0, float(burst), time.monotonic()
        self.requests, self.created, self.lock = 0, int(time.time()), threading.Lock()

    def admit(self) -> None:
        with self.lock:
            now = time.monotonic()
            self.level, self.at = min(self.burst, self.level + (now - self.at) * self.rps), now
            if self.level < 1:
                raise Fail(429, "rate limit exceeded", max(1, -int(-(1 - self.level) // self.rps)))
            self.level -= 1
            if self.flying >= self.in_flight:
                raise Fail(429, "rate limit exceeded")
            self.flying += 1
            self.requests += 1


class Fake(ThreadingHTTPServer):
    daemon_threads = True
    request_queue_size = 256

    def __init__(self, port: int = 0, key: str | None = None, rps: float = 2000, in_flight: int = 64,
                 demo: bool = False, planned: bool = True, strict: bool | None = None) -> None:
        super().__init__(("127.0.0.1", port), Handler)
        if threading.current_thread() is threading.main_thread():
            # Shells start background jobs with SIGINT ignored, and our children would inherit that.
            signal.signal(signal.SIGINT, signal.default_int_handler)
        self.dir = tempfile.mkdtemp(prefix="snowglob-fake-")
        self.rps, self.in_flight, self.demo, self.planned = rps, in_flight, demo, planned
        self.strict = planned if strict is None else strict
        self.lock = threading.Lock()
        self.machines: dict[str, Machine] = {}
        self.templates = {"default": {"name": "default", "image": None, "status": "ready", "size_mib": 64, "built_in": True,
                                      "rootfs_mib": 0}}
        first = self.key("first run")
        first.secret = key or first.secret
        self.secret, first.admin = first.secret, True
        self.keys = [first]
        self.logins: dict[str, Key] = {}
        self.demo_owner: dict[str, str] = {}
        self.awake: dict[tuple[str, int], bool] = {}
        self.count = {"requests": 0, "errors": 0, "limited": 0, "boots": 0}
        self.last_burst = 0.0

    def key(self, label: str, prefix: str | None = None) -> Key:
        return Key(label, self.rps, max(1, 2 * self.rps), self.in_flight, prefix=prefix)

    @property
    def url(self) -> str:
        return f"http://127.0.0.1:{self.server_address[1]}"

    def __enter__(self) -> "Fake":
        threading.Thread(target=self.serve_forever, kwargs={"poll_interval": 0.05}, daemon=True).start()
        return self

    def __exit__(self, *_: object) -> None:
        self.shutdown()
        self.server_close()
        for m in list(self.machines.values()):
            m.delete()
        shutil.rmtree(self.dir, ignore_errors=True)

    def handle_error(self, request: object, client_address: object) -> None:
        if not isinstance(sys.exc_info()[1], (ConnectionError, TimeoutError)):
            super().handle_error(request, client_address)

    # sessions
    def machine(self, id: str) -> Machine:
        m = self.machines.get(id)
        if not m:
            raise Fail(404, f"no session named '{id}'")
        return m

    def make(self, id: str, b: dict) -> tuple[Machine, bool]:
        t = b.get("template") or "default"
        env, expires = env_of(b), b.get("expires_after_s")
        if expires is not None and (isinstance(expires, bool) or not isinstance(expires, int) or not 1 <= expires <= 31_536_000):
            raise Fail(400, "'expires_after_s' must be an integer from 1 to 31536000")
        if not isinstance(t, str):
            raise Fail(400, "'template' must be a string")
        if t not in self.templates:
            raise Fail(404, f"no template named '{t}'")
        if self.templates[t]["status"] != "ready":
            raise Fail(503, f"template '{t}' is {self.templates[t]['status']}")
        if not isinstance(id, str) or not NAME.fullmatch(id):
            raise Fail(400, "'session_id' must be 1-64 letters, digits, '-', '_' or '.'")
        with self.lock:
            if id in self.machines:
                return self.machines[id], False
            self.count["boots"] += 1
            m = self.machines[id] = Machine(self, id, t, env, expires)
            return m, True

    def remove(self, id: str) -> dict:
        self.machine(id)
        self.machines.pop(id).delete()
        return {"deleted": id}

    def sweep(self) -> None:
        """Delete what has expired."""
        with self.lock:
            old = [self.machines.pop(i) for i, m in list(self.machines.items()) if m.expired()]
        for m in old:
            m.delete()

    def fork(self, m: Machine, b: dict) -> dict:
        id, n = b["session_id"] if b.get("session_id") is not None else f"s-{secrets.token_hex(8)}", b.get("count")
        if n is not None:
            if isinstance(n, bool) or not isinstance(n, int) or not 1 <= n <= 256:
                raise Fail(400, "'count' must be 1 to 256")
            ids = [f"{id}-{i + 1}" for i in range(n)]
            if bad := next((i for i in ids if not NAME.fullmatch(i)), None):
                raise Fail(400, f"'{bad}' is not a valid name: use 1-64 letters, digits, '-', '_' or '.'")
            with m.turn:  # an RLock, so that all are forks of the same moment
                if taken := next((i for i in ids if i in self.machines), None):
                    raise Fail(409, f"a session named '{taken}' exists")
                return {"sessions": [self.fork(m, {**b, "session_id": i, "count": None}) for i in ids]}
        if not isinstance(b.get("branch"), (str, type(None))) or not all(
                isinstance(b.get(k, False), bool) for k in ("exact", "history")):
            raise Fail(400, "'branch' must be a string, 'exact' and 'history' booleans")
        with m.turn:
            m.check()
            if b.get("branch") is not None and b["branch"] not in m.branches:
                raise Fail(404, f"no branch named '{b['branch']}'")
            if id in self.machines:
                raise Fail(409, f"a session named '{id}' exists")
            known = repeats(m.branches[b["branch"]] if b.get("branch") is not None else m.s, b, self.planned)
            new, _ = self.make(id, {"template": m.template, "expires_after_s": b.get("expires_after_s")})
            s = m.branches[b["branch"]] if b.get("branch") is not None else m.s
            new.restore(State(s.dir, s.cwd, s.env, s.handler))
            if b.get("history"):
                new.history = [new.adopt(h) for h in m.history]
                new.branches = {n: new.adopt(h) for n, h in m.branches.items()}
                new.steps = m.steps
            m.used = time.time()
        extra = {"expires_after_s": new.expires} if self.planned else {}
        return {"session_id": id, "cwd": new.s.cwd, "template": m.template, "fs_disk": None, "created": True, **extra, **known,
                **({"history": True} if b.get("history") else {})}


def repeats(s: State, b: dict, planned: bool) -> dict:
    """What an answer says about programs known to repeat their random numbers. Copies have no processes here, so a file does."""
    if not planned:
        return {}
    if b.get("fresh") not in (None, "strict"):
        raise Fail(400, "'fresh' must be \"strict\"")
    if b.get("fresh") and b.get("exact"):
        raise Fail(400, "'exact' repeats everything, so 'fresh' cannot be \"strict\"")
    if b.get("exact") or not (Path(s.dir) / "deno").exists():
        return {}
    if b.get("fresh"):
        raise Fail(409, "'deno' (process 7) would repeat its random numbers: stop it first, or leave out 'fresh'")
    return {"repeats_random": [{"pid": 7, "program": "deno"}]}


def env_of(b: dict) -> dict:
    env = {} if b.get("env") is None else b["env"]
    ok = isinstance(env, dict) and all(isinstance(v, str) and k and "=" not in k and "\0" not in k + v for k, v in env.items())
    if not ok:
        raise Fail(400, "'env' must be an object of strings")
    return env


def command(b: dict, rpc: bool) -> dict:
    ms = b.get("timeout_ms", 30_000)
    if isinstance(ms, bool) or not isinstance(ms, int) or ms <= 0:
        raise Fail(400, "'timeout_ms' must be a positive integer")
    q = {"timeout_ms": min(ms, 3_600_000), "env": env_of(b)}
    for k in ("label", "code", "payload") if rpc else ("label", "command"):
        q[k] = b.get(k)
        if q[k] is not None and not isinstance(q[k], str):
            raise Fail(400, f"'{k}' must be a string")
    if rpc and (q["code"] is None) == (q["payload"] is None):
        raise Fail(400, "exactly one of 'code' and 'payload' is required")
    if not rpc and (not q["command"] or "\0" in q["command"]):
        raise Fail(400, "'command' is required")
    return q


def pct(v: list) -> dict | None:
    s = sorted(v)
    return {n: s[min(len(s) - 1, int(len(s) * q))] for n, q in (("p50", .5), ("p95", .95), ("p99", .99), ("max", 1))} if s else None


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server: Fake
    disable_nagle_algorithm = True
    timeout = 120
    wbufsize = -1

    def log_message(self, *a: object) -> None:
        pass

    def reply(self, status: int, body: bytes, kind: str = "application/json", **h: str) -> None:
        self.send_response(status)
        for k, v in {"Content-Type": kind, "Content-Length": str(len(body)), **h}.items():
            self.send_header(k.replace("_", "-"), v)
        if self.close_connection:
            self.send_header("Connection", "close")
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)
        self.wfile.flush()

    def json(self, status: int, j: dict, **h: str) -> None:
        self.reply(status, json.dumps({"ok": True, **j} if status < 400 else j, ensure_ascii=False)
                   .encode("utf-8", "replace"), **h)

    def send_error(self, code: int, message: str | None = None, explain: str | None = None) -> None:
        """Malformed requests end up here."""
        self.close_connection = True
        self.request_version = "HTTP/1.1"
        self.command = self.command or "GET"
        self.json(code, {"ok": False, "error": message or "bad request"})

    def handle_expect_100(self) -> bool:
        super().handle_expect_100()
        self.wfile.flush()
        return True

    def body(self) -> bytes:
        if "chunked" in self.headers.get("Transfer-Encoding", "").lower():
            out = bytearray()
            while True:
                try:
                    n = int(self.rfile.readline(1024).split(b";")[0], 16)
                    if n < 0:
                        raise ValueError
                except ValueError:
                    self.close_connection = True
                    raise Fail(400, "malformed chunked body") from None
                if len(out) + n > MAX_BODY:
                    self.close_connection = True
                    raise Fail(413, "request body too large")
                out += self.rfile.read(n)
                self.rfile.readline(1024)
                if n == 0:
                    return bytes(out)
        raw = self.headers.get("Content-Length", "0")
        if not raw.isdigit():
            self.close_connection = True
            raise Fail(400, "bad Content-Length")
        if int(raw) > MAX_BODY:
            self.close_connection = True
            raise Fail(413, "request body too large")
        b = self.rfile.read(int(raw))
        if len(b) < int(raw):
            raise ConnectionError("client left")
        return b

    def object(self, raw: bool = False) -> dict:
        if not self.data:
            return {}
        try:
            j = json.loads(self.data)
        except (ValueError, RecursionError):
            raise Fail(400, "invalid JSON") from None
        if not isinstance(j, dict):
            raise Fail(400, "the body must be a JSON object")
        if not self.server.planned and not raw:  # like any field a server does not know
            j = {k: v for k, v in j.items() if k not in ("to", "history", "expires_after_s", "session_prefix")}
        return j

    def check_fields(self, seg: list[str]) -> None:
        """Refuse a body with a field we do not know, before anything has happened."""
        if not self.server.strict:
            return
        route = ["*" if seg[1] == "sessions" and (i == 2 or i == 4 and seg[3] == "services") else x for i, x in enumerate(seg)]
        known = FIELDS.get(f"{self.command} /{'/'.join(route)}")
        if known is None or not self.data:
            return  # no such operation, or the body is a file
        known = {n.lstrip("+") for n in known if self.server.planned or n[0] != "+"}
        for k, v in self.object(raw=True).items():
            if k not in known or "." in k:
                raise Fail(400, f"unknown field '{k}'")
            inner = {n.partition(".")[2] for n in known if n.startswith(k + ".")}
            for x in v if inner and isinstance(v, dict) else ():
                if x not in inner:
                    raise Fail(400, f"unknown field '{k}.{x}'")

    def who(self) -> Key:
        srv, h = self.server, self.headers.get("Authorization")
        if h is not None:
            kind, _, secret = h.partition(" ")
            for k in srv.keys:
                if kind.lower() == "bearer" and secrets.compare_digest(k.secret.encode(), secret.strip().encode()):
                    if k.active and (k.expires is None or k.expires > time.time()):
                        return k
            raise Fail(401, "invalid API key")
        c = re.search(r"snowglob_session=([^;\s]+)", self.headers.get("Cookie", ""))
        if not c or c[1] not in srv.logins:
            raise Fail(401, "missing API key: send 'Authorization: Bearer <key>'")
        origin = self.headers.get("Origin", "")
        # As the server without --public-url: exactly http:// and the Host of the request.
        if self.command not in ("GET", "HEAD") and (not self.headers.get("Host") or origin != f"http://{self.headers.get('Host')}"):
            raise Fail(403, "cross-origin request refused")
        return srv.logins[c[1]]

    def handle_any(self) -> None:
        self.t0 = time.monotonic()
        srv, key = self.server, None
        srv.sweep()
        with srv.lock:
            srv.count["requests"] += 1
        try:
            self.data = self.body()
            u = urlsplit(self.path)
            try:
                seg = [unquote(s, errors="strict") for s in u.path.split("/")[1:]]
                self.query = parse_qs(u.query, keep_blank_values=True, errors="strict")
            except ValueError:
                raise Fail(400, "malformed URL") from None
            m = self.command
            if seg == ["healthz"]:
                return self.json(200, {"status": "ok", "active_sessions": len(srv.machines), "healthy_backends": 1,
                                       "total_backends": 1, "version": "fake",
                                       **({"features": [f for f in FEATURES if srv.strict or f != "strict_fields"]} if srv.planned else
                                          {"features": ["strict_fields"]} if srv.strict else {})})
            if seg[:2] == ["api", "console"] and seg[2:] in (["login"], ["logout"]):
                self.check_fields(seg)
            if seg[:2] == ["api", "console"] and self.open_console(m, seg[2:]):
                return
            if seg[0] not in ("v1", "api"):
                return self.reply(200 if "." not in seg[-1] else 404, b"<!doctype html><title>fake snowglob</title>", "text/html")
            k = self.who()
            k.admit()
            key = k
            self.check_fields(seg)
            if seg[0] == "v1":
                self.v1(m, seg[1:], key)
            elif seg[:2] == ["api", "console"]:
                self.console(m, seg[2:], key)
            else:
                raise Fail(404, "no such endpoint")
        except Fail as e:
            srv.count["errors"] += 1
            j = {"ok": False, "error": e.message}
            if e.status in (429, 503):
                if e.status == 429:
                    srv.count["limited"] += 1
                return self.json(e.status, {**j, "retry_after_s": e.retry}, Retry_After=str(e.retry))
            self.json(e.status, j)
        finally:
            if key:
                with key.lock:
                    key.flying -= 1

    do_GET = do_POST = do_PUT = do_DELETE = do_HEAD = do_PATCH = handle_any

    def v1(self, m: str, s: list[str], key: Key) -> None:
        srv = self.server
        if key.expires is not None:
            may = {("POST", o) for o in ("exec", "rpc", "branch", "checkout", "undo")} | {("GET", "files")}
            create = (m, s) == ("POST", ["sessions"])
            if create and self.object().get("session_id") is None:
                self.data = json.dumps({**self.object(), "session_id": f"demo-{secrets.token_hex(8)}"}).encode()
            id = self.object().get("session_id") if create else s[1] if len(s) >= 3 and (m, s[2]) in may else None
            if s[0] != "sessions" or not isinstance(id, str) or not id.startswith("demo-"):
                raise Fail(403, "demo tokens cannot do this")
            if srv.demo_owner.setdefault(id, key.id) != key.id:
                raise Fail(403, "demo tokens cannot do this")
        if key.prefix is not None:
            self.confine(m, s, key.prefix)
        if s[0] == "templates":
            return self.json(*self.templates(m, s[1:]))
        if s[0] != "sessions":
            raise Fail(404, "no such endpoint")
        op = (m, *s[2:3], *(["*"] if len(s) == 4 else []))
        if len(s) == 1:
            if m == "GET":
                want = self.query.get("prefix", [""])[0] if srv.planned else ""
                xs = [x for x in list(srv.machines.values()) if x.id.startswith(key.prefix or "") and x.id.startswith(want)]
                return self.json(200, {"sessions": [x.info() for x in sorted(xs, key=lambda x: -x.used)]})
            if m != "POST":
                raise Fail(405, "no such operation")
            b = self.object()
            x, new = srv.make(b.get("session_id") if b.get("session_id") is not None else f"s-{secrets.token_hex(8)}", b)
            return self.json(200, {"session_id": x.id, "cwd": x.s.cwd, "template": x.template, "fs_disk": None, "created": new,
                                   **({"expires_after_s": x.expires} if srv.planned else {})})
        id = s[1]
        if op in (("POST", "exec"), ("POST", "rpc"), ("POST", "exec", "*")):
            return self.run(id, s[2:])
        if op == ("GET",):
            return self.json(200, {"session": srv.machine(id).info()})
        if op == ("DELETE",):
            return self.json(200, srv.remove(id))
        known = {"files", "branch", "checkout", "undo", "interrupt", "park", "services", "status", "fork", "exec", "rpc"}
        if srv.planned:
            known |= {"checkpoints", "branches"}
        if len(s) > 4 or (len(s) > 2 and s[2] not in known):
            raise Fail(404 if len(s) > 4 else 405, "no such operation")
        x = srv.machine(id)
        f = getattr(self, "op_" + "_".join(op).lower().replace("*", "one"), None)
        if not f:
            raise Fail(405, "no such operation")
        r = f(x, s[3] if len(s) == 4 else None)
        if r is not None:
            self.json(200, r)

    def confine(self, m: str, s: list[str], prefix: str) -> None:
        """Rules for a key that is limited to sessions with a prefix."""
        if s[0] == "templates" and m != "GET":
            raise Fail(403, "this key cannot change templates")
        if s[0] != "sessions":
            return
        b = self.object() if m == "POST" else {}
        makes = s[2:] == ["fork"] or len(s) == 1 and m == "POST"
        if len(s) > 1 and not s[1].startswith(prefix):
            if s[2:] == ["rpc"] and b.get("ephemeral") is True:
                return
            if not (s[2:] == ["rpc"] and b.get("create_if_missing") is True):
                raise Fail(404, f"no session named '{s[1]}'")
            raise Fail(403, f"this key is limited to sessions whose id starts with '{prefix}'")
        if makes:
            id = b.get("session_id")
            if id is None:
                self.data = json.dumps({**b, "session_id": prefix + secrets.token_hex(8)}).encode()
            elif isinstance(id, str) and not id.startswith(prefix):
                raise Fail(403, f"this key is limited to sessions whose id starts with '{prefix}'")

    def run(self, id: str, op: list[str]) -> None:
        srv, b = self.server, self.object()
        if op[1:] not in ([], ["stream"]) or (op[0] == "rpc" and op[1:]):
            raise Fail(405, "no such operation")
        q = command(b, op[0] == "rpc")
        throwaway = b.get("ephemeral") is True
        if throwaway:
            x = Machine(srv, id, "default", {})
            srv.count["boots"] += 1
        elif id not in srv.machines and b.get("create_if_missing") is True:
            x = srv.make(id, {"template": b.get("template")})[0]
        else:
            x = srv.machine(id)
        try:
            if op == ["rpc"]:
                self.json_result(x.rpc(q, self.t0))
            elif op == ["exec"]:
                self.json_result(x.exec(q, None, self.t0))
            else:
                self.stream(x, q)
        finally:
            if throwaway:
                x.delete()

    def json_result(self, r: dict) -> None:
        self.reply(200, json.dumps(r, ensure_ascii=False).encode())

    def stream(self, x: Machine, q: dict) -> None:
        sse, old = "text/event-stream" in self.headers.get("Accept", ""), self.request_version == "HTTP/1.0"
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream" if sse else "application/x-ndjson")
        self.send_header("Cache-Control", "no-store")
        if old:
            self.close_connection = True
        else:
            self.send_header("Transfer-Encoding", "chunked")
        if self.close_connection:
            self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.flush()

        def event(kind: str, j: dict) -> bool:
            line = json.dumps({"type": kind, **j}, ensure_ascii=False)
            b = (f"event: {kind}\ndata: {line}\n\n" if sse else line + "\n").encode()
            try:
                self.wfile.write(b if old else b"%x\r\n%s\r\n" % (len(b), b))
                self.wfile.flush()
                return True
            except OSError:
                self.close_connection = True
                return False

        try:
            r = x.exec(q, lambda k, t: event(k, {"data": t}), self.t0)
        except Fail as e:
            r = {"ok": False, "error": e.message}
        if event("exit", r) and not old:
            self.wfile.write(b"0\r\n\r\n")
            self.wfile.flush()

    # operations of a session, by method and path
    def path_arg(self, x: Machine) -> tuple[str, str]:
        p = self.query.get("path", [""])[0]
        if not p or "\0" in p or p.endswith("/"):
            raise Fail(400, "'path' must name a file")
        if p.startswith("/") and not p.startswith("/work/"):
            raise Fail(400, "paths must be inside /work")
        full = os.path.normpath("/work/" + p[6:] if p.startswith("/work/") else "/work/" + p)
        if not full.startswith("/work/"):
            raise Fail(400, "paths must be inside /work")
        # A link must not lead outside either; this is somebody's real computer.
        if not os.path.realpath(x.host(full)).startswith(os.path.realpath(x.work) + "/"):
            raise Fail(400, "paths must be inside /work")
        return full, x.host(full)

    def op_get_files(self, x: Machine, _: None) -> None:
        guest, host = self.path_arg(x)
        try:
            if os.path.getsize(host) > MAX_FILE:
                raise Fail(413, f"{guest}: larger than 1 MiB")
            data = Path(host).read_bytes()
        except (FileNotFoundError, NotADirectoryError):
            raise Fail(404, f"{guest}: no such file") from None
        except OSError as e:
            raise Fail(400, f"{guest}: {e.strerror}") from None
        x.used = time.time()
        self.reply(200, data, "application/octet-stream")

    def op_put_files(self, x: Machine, _: None) -> dict:
        guest, host = self.path_arg(x)
        if len(self.data) > MAX_FILE:
            raise Fail(413, "files are limited to 1 MiB")
        with x.turn:
            x.check()
            step = x.push("write", guest)
            try:
                os.makedirs(os.path.dirname(host), exist_ok=True)
                with open(host, "wb") as f:
                    f.write(self.data)
            except OSError as e:
                shutil.rmtree(x.history.pop().dir, ignore_errors=True)
                raise Fail(400, f"cannot write {guest}: {e.strerror}") from None
            x.used = time.time()
        return {"path": guest, "bytes": len(self.data), "vms_summoned": 0, **({"checkpoint": step} if self.server.planned else {})}

    def named(self) -> str:
        n = self.object().get("name")
        if not isinstance(n, str) or not 1 <= len(n.encode()) <= 128:
            raise Fail(400, "'name' must be a string of 1 to 128 bytes")
        return n

    def timed(self, x: Machine, **extra: object) -> dict:
        x.used = time.time()
        ns = int((time.monotonic() - self.t0) * 1e9)
        return {"elapsed_us": ns // 1000, "elapsed_ns": ns, "cwd": x.s.cwd, "mode": x.mode(), **extra}

    def op_post_branch(self, x: Machine, _: None) -> dict:
        name = self.named()
        with x.turn:
            x.check()
            if name not in x.branches and len(x.branches) >= 64:
                raise Fail(409, "too many branches")
            old = x.branches.pop(name, None)
            x.branches[name] = x.save()
            if old:
                shutil.rmtree(old.dir, ignore_errors=True)
        return {"branch": self.timed(x, name=name, durable_fs=False, fs_disk=None)}

    def op_post_checkout(self, x: Machine, _: None) -> dict:
        name = self.named()
        with x.turn:
            x.check()
            if name not in x.branches:
                raise Fail(404, f"no branch named '{name}'")
            known = repeats(x.branches[name], self.object(), self.server.planned)
            x.restore(x.branches[name])
        return {"branch": self.timed(x, name=name, durable_fs=False, fs_disk=None, **known)}

    def op_get_checkpoints(self, x: Machine, _: None) -> dict:
        with x.turn:
            return {"checkpoints": [s.step for s in x.history]}

    def op_delete_branches_one(self, x: Machine, name: str) -> dict:
        with x.turn:
            x.check()
            if name not in x.branches:
                raise Fail(404, f"no branch named '{name}'")
            shutil.rmtree(x.branches.pop(name).dir, ignore_errors=True)
            x.used = time.time()
        return {"deleted": name}

    def op_post_undo(self, x: Machine, _: None) -> dict:
        to = self.object().get("to")
        if to is not None and (isinstance(to, bool) or not isinstance(to, int) or to < 1):
            raise Fail(400, "'to' must be the id of a checkpoint")
        with x.turn:
            x.check()
            at = len(x.history) - 1 if to is None else next((i for i, s in enumerate(x.history) if s.step["id"] == to), None)
            if at is None:
                raise Fail(404, f"no checkpoint {to}")
            hit = at >= 0
            known = repeats(x.history[at], self.object(), self.server.planned) if hit else {}
            if hit:
                gone = x.history[at:]
                del x.history[at:]
                x.restore(gone[0])
                to = gone[0].step["id"]
                for s in gone:
                    shutil.rmtree(s.dir, ignore_errors=True)
            left = len(x.history)
        extra = {"to": to, **known} if self.server.planned else {}
        return {"undo": self.timed(x, reverted=hit, checkpoints_remaining=left, **extra)}

    def op_post_interrupt(self, x: Machine, _: None) -> dict:
        return {"interrupted": x.interrupt()}

    def op_post_park(self, x: Machine, _: None) -> dict:
        x.parked = x.proc is None
        return {"parked": x.parked, "vms_alive": 0}

    def op_post_fork(self, x: Machine, _: None) -> dict:
        return self.server.fork(x, self.object())

    def op_get_status(self, x: Machine, _: None) -> dict:
        st = {"mode": x.mode(), "cwd": x.s.cwd, "env_vars": len(x.s.env), "checkpoints": len(x.history),
              "branches": sorted(x.branches), "disk_delta_kib": 0, "ram_delta_kib": 0, "fs_disk": None,
              "services_count": len(x.services()), "vms_alive": int(x.proc is not None)}
        return {"session_id": x.id, "cwd": x.s.cwd, "status": st}

    def op_get_services(self, x: Machine, _: None) -> dict:
        return {"services": [{"port": p, "tap_port": p, "bind_addr": "127.0.0.1", "label": "process", "ram_kib": 0,
                              "disk_kib": 0, "wake_count": 0, "last_wake_us": 0, "last_sleep_us": 0, "last_wake_ns": 0,
                              "last_sleep_ns": 0, "sleep_through_timers": self.server.awake.get((x.id, p), False)}
                             for p in sorted(x.services())]}

    def op_put_services_one(self, x: Machine, port: str) -> dict:
        on = self.object().get("sleep_through_timers")
        if not port.isdigit() or not isinstance(on, bool):
            raise Fail(400, "'sleep_through_timers' must be true or false")
        if int(port) not in x.services():
            raise Fail(404, f"nothing listens on port {port}")
        self.server.awake[x.id, int(port)] = on
        return {"port": int(port), "sleep_through_timers": on}

    def op_delete_services_one(self, x: Machine, port: str) -> dict:
        if port != "all" and not (port.isdigit() and int(port) < 65536):
            raise Fail(400, "port must be a number or 'all'")
        hit = {p: pids for p, pids in x.services().items() if port in ("all", str(p))}
        for pids in hit.values():
            x.kill(pids)
        return {"stopped": len(hit), "target": port, "cwd": x.s.cwd}

    def templates(self, m: str, s: list[str]) -> tuple[int, dict]:
        ts = self.server.templates
        if m == "GET" and not s:
            return 200, {"templates": list(ts.values())}
        if m == "POST" and not s:
            b = self.object()
            name, image, size = b.get("name"), b.get("image"), b.get("size_mib", 2048)
            if not isinstance(name, str) or not NAME.fullmatch(name) or name == "default":
                raise Fail(400, "'name' must be 1-64 letters, digits, '-', '_' or '.', and not 'default'")
            if not isinstance(image, str) or not image:
                raise Fail(400, "'image' is required")
            if isinstance(size, bool) or not isinstance(size, int) or not 32 <= size <= 32768:
                raise Fail(400, "'size_mib' must be 32 to 32768")
            old = ts.get(name)
            if old and old["status"] == "ready" and old["image"] == image and not b.get("force_rebuild"):
                return 200, {"template": old}
            t = ts[name] = {"name": name, "image": image, "status": "building", "error": None, "size_mib": size, "built_in": False,
                              "rootfs_mib": 0}

            def finish() -> None:
                bad = "does-not-exist" in image
                t.update(status="failed" if bad else "ready", error=f"{image}: not found" if bad else None)

            threading.Timer(0.3, finish).start()
            return 202, {"template": dict(t)}
        if len(s) == 1 and m in ("GET", "DELETE"):
            if m == "DELETE" and s[0] == "default":
                raise Fail(403, "the built-in template cannot be deleted")
            if s[0] not in ts:
                raise Fail(404, f"no template named '{s[0]}'")
            return 200, {"template": ts[s[0]]} if m == "GET" else {"deleted": ts.pop(s[0])["name"]}
        raise Fail(405, "method not allowed")

    # console
    def open_console(self, m: str, s: list[str]) -> bool:
        """Endpoints that need no key. False if this is not one of them."""
        srv = self.server
        op = (m, *s)
        if op == ("POST", "login"):
            t = self.object().get("token")
            hit = next((k for k in srv.keys if k.secret == t and k.active and k.expires is None and k.prefix is None), None)
            if not hit:
                raise Fail(401, "that is not a valid token")
            c = secrets.token_hex(32)
            srv.logins[c] = hit
            self.json(200, {}, Set_Cookie=f"snowglob_session={c}; Path=/; HttpOnly; SameSite=Strict")
        elif op == ("POST", "logout"):
            c = re.search(r"snowglob_session=([^;\s]+)", self.headers.get("Cookie", ""))
            srv.logins.pop(c[1] if c else "", None)
            self.json(200, {}, Set_Cookie="snowglob_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0")
        elif op == ("GET", "me"):
            try:
                self.who()
            except Fail:
                self.json(200, {"authenticated": False})
                return True
            lim = {"rate_limit_rps": srv.rps, "burst_capacity": 2 * srv.rps, "max_in_flight": srv.in_flight, "max_active_keys": 20}
            self.json(200, {"authenticated": True, "user": {"name": "local", "tenant_id": "local", "tier": "local", "limits": lim}})
        elif op == ("GET", "comparison"):
            self.json(200, {"measured_at": None, "host": None, "method": None, "rows": []})
        elif op == ("GET", "demo-token"):
            if not srv.demo:
                raise Fail(404, "the demo is switched off")
            k = Key("demo", 12, 40, 6, time.time() + 300)
            srv.keys.append(k)
            self.json(200, {"token": k.secret, "expires_at_unix": int(k.expires or 0), "api_base": ""})
        else:
            return False
        return True

    def console(self, m: str, s: list[str], key: Key) -> None:
        srv, op = self.server, (m, *s)
        if key.expires is not None:
            raise Fail(403, "demo tokens cannot use the console")
        if key.prefix is not None:
            raise Fail(403, "a key that is limited to some sessions cannot use the console")
        if op == ("GET", "keys"):
            self.json(200, {"keys": [
                {"key_id": k.id, "prefix": k.secret[:13], "label": k.label, "active": k.active, "rate_limit_rps": k.rps,
                 "max_in_flight": k.in_flight, "requests_total": k.requests, "created_unix": k.created,
                 **({"session_prefix": k.prefix} if srv.planned else {})}
                for k in srv.keys if k.expires is None]})
        elif s[:1] == ["keys"] and m in ("POST", "DELETE") and not key.admin:
            raise Fail(403, "only an admin token makes and revokes keys; `snowglob keys admin LABEL` makes one")
        elif op == ("POST", "keys"):
            b = self.object()
            prefix = b.get("session_prefix")
            if prefix is not None and not (isinstance(prefix, str) and len(prefix) <= 40 and NAME.fullmatch(prefix)):
                raise Fail(400, "'session_prefix' must be 1 to 40 characters that can start a session id")
            k = srv.key(str(b.get("label") or "default")[:80], prefix)
            srv.keys.append(k)
            self.json(200, {"api_key": k.secret, "key_id": k.id, **({"session_prefix": prefix} if srv.planned else {})})
        elif m == "DELETE" and len(s) == 2 and s[0] == "keys":
            k = next((k for k in srv.keys if k.id == s[1]), None)
            if not k:
                raise Fail(404, "no such key")
            k.active = False
            self.json(200, {})
        elif op == ("GET", "stats"):
            n = len(srv.machines)
            self.json(200, {"boots_per_sec": 0, "capacity_per_sec": 1, "boots_total": srv.count["boots"], "sessions": n,
                            "machines_asleep": n, "machines_running": 0, "live_frames_kib": 0, "workers": 1,
                            "burst": {"max_count": 50, "cooldown_s": 1}})
        elif op == ("GET", "usage"):
            c = srv.count
            self.json(200, {"usage": {"requests_total": c["requests"], "errors_total": c["errors"],
                                      "rate_limited_total": c["limited"], "active_keys": sum(k.active for k in srv.keys),
                                      "avg_summon_us": 1, "avg_exec_us": 1, "avg_wal_us": 0, "avg_summon_ns": 1000}})
        elif op == ("GET", "sessions"):
            self.json(200, {"sessions": [x.info() for x in srv.machines.values()]})
        elif m == "DELETE" and len(s) == 2 and s[0] == "sessions":
            self.json(200, srv.remove(s[1]))
        elif s and s[0] == "templates":
            self.json(*self.templates(m, s[1:]))
        elif op == ("POST", "playground"):
            b = self.object()
            q = command({"code": b.get("code"), "timeout_ms": 10_000}, True)
            id = b.get("session_id")
            x = srv.make(id, {})[0] if id is not None else Machine(srv, f"play-{secrets.token_hex(6)}", "default", {})
            r = x.rpc(q, self.t0)
            if id is None:
                x.delete()
            res = {k: r["result"][k] for k in ("output", "exit_code", "summon_us", "exec_us", "wal_sync_us", "summon_ns")}
            self.json(200, {"session_id": x.id, "backend_id": socket.gethostname(), **res})
        elif op == ("POST", "burst"):
            n = self.object().get("count", 10)
            n = max(1, min(50, n)) if isinstance(n, int) else 10
            if time.monotonic() - srv.last_burst < 1:
                raise Fail(429, "one burst per second")
            srv.last_burst = time.monotonic()
            us = [random.uniform(5, 50) for _ in range(n)]  # nothing is measured here
            ns = [int(u * 1000) for u in us]
            self.json(200, {"count": n, "failed": 0, "wall_us": sum(us), "samples_us": us, "samples_ns": ns, "done_us": us,
                            "hosts": {socket.gethostname(): n}, "summon_us": pct(us), "summon_ns": pct(ns)})
        else:
            raise Fail(404, "no such endpoint")


def main() -> None:
    a = argparse.ArgumentParser(description="Test double for the snowglob API. Runs commands on this computer.")
    a.add_argument("--port", type=int, default=8788)
    a.add_argument("--key")
    a.add_argument("--rps", type=float, default=2000)
    a.add_argument("--in-flight", type=int, default=64)
    a.add_argument("--demo", action="store_true")
    a.add_argument("--today", action="store_true", help="leave out what docs/HTTP_API.md calls planned")
    a.add_argument("--strict", action="store_true", help="with --today: refuse unknown fields all the same")
    o = a.parse_args()
    with Fake(o.port, o.key, o.rps, o.in_flight, o.demo, not o.today, o.strict or not o.today) as f:
        print(f"listening on {f.url}\nAPI key: {f.secret}", flush=True)
        signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
        try:
            while True:
                time.sleep(3600)
        except (KeyboardInterrupt, SystemExit):
            pass


if __name__ == "__main__":
    main()
