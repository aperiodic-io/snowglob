"""What all tests share: a plain HTTP client and checks for the shapes in docs/HTTP_API.md."""
from __future__ import annotations

import http.client
import json
import os
import socket
import threading
import time
import unittest
import uuid
from concurrent.futures import ThreadPoolExecutor
from typing import Any, Callable, Iterator
from urllib.parse import quote, urlsplit

URL = os.environ.get("SNOWGLOB_URL", "http://127.0.0.1:8787")
KEY = os.environ.get("SNOWGLOB_API_KEY", "")
HOST, PORT = urlsplit(URL).hostname or "127.0.0.1", urlsplit(URL).port or 80
LOCAL = HOST in ("127.0.0.1", "localhost", "::1")
NUM = (int, float)

RESULT = {"exit_code": int, "output": str, "summon_us": NUM, "exec_us": NUM, "vanish_us": NUM, "wal_sync_us": NUM,
          "summon_ns": int, "exec_ns": int, "vanish_ns": int, "wal_sync_ns": int, "activation_epoch": int,
          "disk_delta_kib": int, "ram_delta_kib": int, "transition": (str, type(None)), "mode_label": str, "icount": int}
SESSION = {"session_id": str, "template": str, "cwd": str, "mode": str, "age_s": NUM, "idle_secs": NUM,
           "snapshot_ram_kib": int, "ram_delta_kib": int, "disk_delta_kib": int}
STATUS = {"mode": str, "cwd": str, "env_vars": int, "checkpoints": int, "branches": list, "disk_delta_kib": int,
          "ram_delta_kib": int, "fs_disk": (str, type(None)), "services_count": int, "vms_alive": int}
BRANCH = {"name": str, "durable_fs": bool, "elapsed_us": NUM, "elapsed_ns": int, "cwd": str, "mode": str,
          "fs_disk": (str, type(None))}
UNDO = {"reverted": bool, "elapsed_us": NUM, "elapsed_ns": int, "cwd": str, "mode": str, "checkpoints_remaining": int}
SERVICE = {"port": int, "tap_port": int, "bind_addr": str, "label": str, "ram_kib": int, "disk_kib": int,
           "wake_count": int, "last_wake_us": NUM, "last_sleep_us": NUM}
TEMPLATE = {"name": str, "image": (str, type(None)), "status": str, "size_mib": int, "built_in": bool}


class Reply:
    def __init__(self, status: int, headers: Any, raw: bytes) -> None:
        self.status, self.headers, self.raw = status, headers, raw

    @property
    def json(self) -> Any:
        return json.loads(self.raw)

    def __repr__(self) -> str:
        return f"HTTP {self.status} {self.raw[:300]!r}"


def request(method: str, path: str, body: Any = None, *, key: str | None = KEY, headers: dict[str, str] | None = None,
            conn: http.client.HTTPConnection | None = None, timeout: float = 60) -> Reply:
    """One request, on a connection of its own unless given one. dict and list bodies become JSON."""
    h = {"Authorization": f"Bearer {key}"} if key else {}
    if isinstance(body, (dict, list)):
        body, h["Content-Type"] = json.dumps(body).encode(), "application/json"
    h.update(headers or {})
    c = conn or http.client.HTTPConnection(HOST, PORT, timeout=timeout)
    try:
        c.request(method, path, body, h)
        r = c.getresponse()
        return Reply(r.status, r.headers, r.read())
    finally:
        if conn is None:
            c.close()


def dial(timeout: float = 30, rcvbuf: int = 0) -> socket.socket:
    s = socket.socket(socket.AF_INET6 if ":" in HOST else socket.AF_INET)
    if rcvbuf:
        s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, rcvbuf)
    s.settimeout(timeout)
    s.connect((HOST, PORT))
    return s


def head(method: str, path: str, *lines: str, version: str = "1.1", key: str = KEY) -> bytes:
    h = [f"{method} {path} HTTP/{version}", f"Host: {HOST}:{PORT}", f"Authorization: Bearer {key}", *lines]
    return "\r\n".join(h).encode() + b"\r\n\r\n"


def read_all(s: socket.socket) -> bytes:
    out = bytearray()
    try:
        while b := s.recv(65536):
            out += b
    except ConnectionResetError:
        pass
    return bytes(out)


def together(n: int, f: Callable[[int], Any]) -> list[Any]:
    with ThreadPoolExecutor(n) as p:
        return list(p.map(f, range(n)))


class Case(unittest.TestCase):
    maxDiff = 2000

    def call(self, method: str, path: str, body: Any = None, **kw: Any) -> Reply:
        """Like `request`, but wait out rate limits, which only tests/test_limits.py is about."""
        for _ in range(60):
            r = request(method, path, body, **kw)
            if r.status != 429 or "rate limit" not in r.raw.decode("utf-8", "replace"):
                return r
            time.sleep(float(r.headers.get("Retry-After") or 1))
        return r

    def ok(self, r: Reply, status: int = 200) -> Any:
        self.assertEqual(r.status, status, r)
        self.assertEqual(r.headers.get_content_type(), "application/json")
        j = r.json
        self.assertIs(j["ok"], True, j)
        return j

    def refused(self, r: Reply, *status: int) -> str:
        """Every error has one envelope; 429 and 503 also agree on their retry delay."""
        self.assertIn(r.status, status or range(400, 500), r)
        self.assertEqual(r.headers.get_content_type(), "application/json", r)
        j = r.json
        self.assertIs(j.get("ok"), False, r)
        self.assertIsInstance(j.get("error"), str, r)
        self.assertTrue(j["error"], r)
        if r.status in (429, 503):
            self.assertRegex(r.headers["Retry-After"], r"^[1-9]\d*$")
            self.shape(j, {"retry_after_s": int})
            self.assertGreaterEqual(j["retry_after_s"], 1)
            self.assertEqual(int(r.headers["Retry-After"]), j["retry_after_s"])
        else:
            self.assertIsNone(r.headers.get("Retry-After"), r)
            self.assertNotIn("retry_after_s", j)
        return j["error"]

    def shape(self, value: Any, shape: dict[str, Any]) -> None:
        self.assertIsInstance(value, dict)
        for k, t in shape.items():
            self.assertIn(k, value)
            self.assertIsInstance(value[k], t, f"{k} in {value}")
            if t is not bool:
                self.assertNotIsInstance(value[k], bool, k)

    def session(self, **body: Any) -> "Session":
        id = f"ct-{uuid.uuid4().hex[:16]}"
        self.addCleanup(self.call, "DELETE", f"/v1/sessions/{id}")
        self.ok(self.call("POST", "/v1/sessions", {"session_id": id, **body}))
        return Session(self, id)

    def eventually(self, f: Callable[[], Any], what: str, within: float = 10) -> Any:
        end = time.monotonic() + within
        while time.monotonic() < end:
            if v := f():
                return v
            time.sleep(0.05)
        self.fail(f"not within {within} s: {what}")


class Session:
    def __init__(self, t: Case, id: str) -> None:
        self.t, self.id, self.path = t, id, f"/v1/sessions/{id}"

    def call(self, method: str, op: str, body: Any = None, **kw: Any) -> Reply:
        return self.t.call(method, f"{self.path}/{op}", body, **kw)

    def post(self, op: str, body: Any = None, **kw: Any) -> Reply:
        return self.call("POST", op, {} if body is None else body, **kw)

    def exec(self, command: str, code: int | None = 0, **kw: Any) -> dict[str, Any]:
        """Run a command that is expected to end with `code`; returns the result."""
        r = self.t.ok(self.post("exec", {"command": command, **kw}))
        if code is not None:
            self.t.assertEqual(r["result"]["exit_code"], code, r)
        return r["result"]

    def out(self, command: str, **kw: Any) -> str:
        return self.exec(command, **kw)["output"]

    def rpc(self, code: str, **kw: Any) -> dict[str, Any]:
        return self.t.ok(self.post("rpc", {"code": code, **kw}))["result"]

    def file(self, path: str) -> str:
        return f"{self.path}/files?path={quote(path, safe='')}"

    def put(self, path: str, data: bytes, **kw: Any) -> Reply:
        return self.t.call("PUT", self.file(path), data, **kw)

    def get(self, path: str) -> Reply:
        return self.t.call("GET", self.file(path))

    def status(self) -> dict[str, Any]:
        return self.t.ok(self.call("GET", "status"))["status"]

    def later(self, command: str, **kw: Any) -> "Later":
        """Start a command on another thread and wait until it runs."""
        l = Later(lambda: self.post("exec", {"command": command, **kw}))
        self.t.eventually(lambda: self.status()["mode"] == "running", "the command is running")
        return l

    def stream(self, command: str, *, accept: str = "application/x-ndjson", **kw: Any) -> "Events":
        return Events(self, command, accept, kw)


class Later:
    def __init__(self, f: Callable[[], Reply]) -> None:
        self.box: list[Any] = []
        self.thread = threading.Thread(target=self._go, args=(f,), daemon=True)
        self.thread.start()

    def _go(self, f: Callable[[], Reply]) -> None:
        try:
            self.box.append(f())
        except Exception as e:
            self.box.append(e)

    def get(self, within: float = 15) -> Reply:
        self.thread.join(within)
        if not self.box:
            raise AssertionError(f"no reply within {within} s")
        if isinstance(self.box[0], Exception):
            raise self.box[0]
        return self.box[0]


class Events:
    """An NDJSON stream."""

    def __init__(self, s: Session, command: str, accept: str, extra: dict[str, Any]) -> None:
        self.t = s.t
        self.conn = http.client.HTTPConnection(HOST, PORT, timeout=60)
        self.t.addCleanup(self.conn.close)
        body = json.dumps({"command": command, **extra}).encode()
        self.conn.request("POST", f"{s.path}/exec/stream", body,
                          {"Authorization": f"Bearer {KEY}", "Accept": accept, "Content-Type": "application/json"})
        self.r = self.conn.getresponse()

    def __iter__(self) -> Iterator[dict[str, Any]]:
        self.t.assertEqual(self.r.status, 200)
        while line := self.r.readline():
            if line.strip():  # blank lines keep quiet streams open
                yield json.loads(line)

    def all(self) -> tuple[str, str, dict[str, Any]]:
        """stdout, stderr and the exit event, which must be the last one."""
        ev = list(self)
        self.t.assertTrue(ev, "empty stream")
        self.t.assertEqual([e["type"] for e in ev].count("exit"), 1, ev[-3:])
        self.t.assertEqual(ev[-1]["type"], "exit")
        text = {k: "".join(e["data"] for e in ev if e["type"] == k) for k in ("stdout", "stderr")}
        return text["stdout"], text["stderr"], ev[-1]
