"""A scripted MCP client for both transports, and the servers to test against. No model is involved."""
from __future__ import annotations

import http.client
import itertools
import json
import os
import queue
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
MCP, SDK = HERE.parent, HERE.parents[1] / "sdk"
sys.path[:0] = [str(MCP), str(SDK / "python/src"), str(SDK / "conformance")]

from fake_server import Fake  # noqa: E402

#: Test against the API without what docs/HTTP_API.md calls planned.
TODAY = "TODAY" in os.environ
VERSION = "2026-07-28"
P = "io.modelcontextprotocol/"
SECRET = "test-secret-" + "x" * 32


def meta(version=VERSION, **more):
    return {P + "protocolVersion": version, P + "clientInfo": {"name": "scripted", "version": "0"},
            P + "clientCapabilities": {}, **more}


class Failure(Exception):
    """A JSON-RPC error."""

    def __init__(self, error, status=None):
        super().__init__(error["message"])
        self.code, self.data, self.status = error["code"], error.get("data"), status


class Agent:
    """Calls tools as a model would. `machine` is filled in once `start` has been called."""

    machine = None

    def call(self, name, /, **args):
        """Returns the text. Fails if the tool says that it failed."""
        text, failed = self.attempt(name, **args)
        assert not failed, text
        return text

    def fails(self, name, /, **args):
        text, failed = self.attempt(name, **args)
        assert failed, text
        return text

    def attempt(self, name, /, **args):
        args = {k.rstrip("_"): v for k, v in args.items()}
        if self.machine and name != "start":
            args = {"machine": self.machine, **args}
        r = self.request("tools/call", {"name": name, "arguments": args})
        assert [c["type"] for c in r["content"]] == ["text"], r
        return r["content"][0]["text"], r["isError"]

    def start(self, **args):
        self.machine = re.search(r"m-[0-9a-f]{24}", self.call("start", **args))[0]
        return self

    def run(self, command, **args):
        """The output without our first line."""
        return self.call("run", command=command, **args).partition("\n")[2]


def undo(text):
    return re.search(r"undo: (#\w+)", text)[1]


class Stdio(Agent):
    def __init__(self, url, key, *args, modern=True):
        env = {**os.environ, "SNOWGLOB_URL": url, "SNOWGLOB_API_KEY": key}
        self.p = subprocess.Popen([str(MCP / "snowglob-mcp"), "stdio", *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE, env=env)
        self.ids, self.modern = itertools.count(1), modern
        self.inbox, self.notes, self.waiting, self.lock = queue.Queue(), [], {}, threading.Lock()
        threading.Thread(target=self.reader, daemon=True).start()

    def reader(self):
        for line in self.p.stdout:
            m = json.loads(line)
            if "method" in m:
                self.notes.append(m)
            elif m.get("id") in self.waiting:
                self.waiting[m["id"]].put(m)
            else:
                self.inbox.put(m)

    def write(self, data):
        with self.lock:
            self.p.stdin.write(data if isinstance(data, bytes) else json.dumps(data).encode() + b"\n")
            self.p.stdin.flush()

    def begin(self, method, params=None, **more):
        id = next(self.ids)
        self.waiting[id] = queue.Queue()
        params = dict(params or {})
        if self.modern:
            params["_meta"] = meta(**more)
        elif more:
            params["_meta"] = more
        self.write({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        return id

    def finish(self, id, timeout=60):
        m = self.waiting[id].get(timeout=timeout)
        if "error" in m:
            raise Failure(m["error"])
        return m["result"]

    def request(self, method, params=None, **more):
        return self.finish(self.begin(method, params, **more))

    def close(self):
        self.p.stdin.close()
        code = self.p.wait(10)
        err = self.p.stderr.read().decode()
        self.p.stderr.close()
        self.p.stdout.close()
        return code, err


class Web:
    """The HTTP server as a process."""

    def __init__(self, url, key, *args):
        env = {**os.environ, "SNOWGLOB_URL": url, "SNOWGLOB_API_KEY": key, "SNOWGLOB_MCP_SECRET": SECRET}
        self.p = subprocess.Popen([str(MCP / "snowglob-mcp"), "http", "--port", "0", *args], stderr=subprocess.PIPE, env=env)
        self.port = int(re.search(rb":(\d+)/mcp", self.p.stderr.readline())[1])

    def close(self):
        self.p.terminate()
        self.p.wait(10)
        self.p.stderr.close()


class Remote(Agent):
    def __init__(self, port, token):
        self.port, self.token, self.ids = port, token, itertools.count(1)

    def post(self, body, headers=None, method="POST", path="/mcp"):
        """One request with exactly these headers. Returns status, headers and body."""
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=60)
        try:
            c.request(method, path, body if isinstance(body, bytes) else json.dumps(body).encode(), headers or {})
            r = c.getresponse()
            return r.status, {k.lower(): v for k, v in r.getheaders()}, r.read()
        finally:
            c.close()

    def headers(self, method, name=None, version=VERSION):
        h = {"Content-Type": "application/json", "Accept": "application/json, text/event-stream",
             "MCP-Protocol-Version": version, "Mcp-Method": method, "Authorization": f"Bearer {self.token}"}
        return {**h, "Mcp-Name": name} if name else h

    def body(self, method, params=None, **more):
        return {"jsonrpc": "2.0", "id": next(self.ids), "method": method, "params": {**(params or {}), "_meta": meta(**more)}}

    def request(self, method, params=None, **more):
        body = self.body(method, params, **more)
        status, headers, raw = self.post(body, self.headers(method, (params or {}).get("name")))
        messages = events(raw) if headers["content-type"] == "text/event-stream" else [json.loads(raw)]
        *self.notes, last = messages
        assert last["id"] == body["id"]
        if "error" in last:
            raise Failure(last["error"], status)
        assert status == 200
        return last["result"]


def events(raw):
    return [json.loads(e[6:]) for e in raw.decode().split("\n\n") if e.startswith("data: ")]


def token(name, days=1.0):
    from snowglob_mcp.http import Tokens
    return Tokens(SECRET).make(name, days)


class Case(unittest.TestCase):
    """Starts one fake snowglob server per class."""

    maxDiff = None

    #: Whether each test gets a server of its own.
    apart = False

    @classmethod
    def setUpClass(cls):
        if not cls.apart:
            cls.fake = Fake(planned=not TODAY, strict=True)
            cls.fake.__enter__()
            cls.addClassCleanup(cls.fake.__exit__)

    def setUp(self):
        if self.apart:
            self.fake = Fake(planned=not TODAY, strict=True)
            self.fake.__enter__()
            self.addCleanup(self.fake.__exit__)

    def stdio(self, *args, **kw):
        a = Stdio(self.fake.url, self.fake.secret, *args, **kw)
        self.addCleanup(lambda: a.p.poll() is None and a.close())
        return a

    def web(self, *args):
        w = Web(self.fake.url, self.fake.secret, *args)
        self.addCleanup(w.close)
        return w

    def sessions(self):
        return sorted(self.fake.machines)


class Postgres:
    """A throwaway native cluster. The fake server cannot copy a running one, so branches use different databases."""

    BIN = next(iter(sorted(Path("/usr/lib/postgresql").glob("*/bin"), reverse=True)), None)

    def __init__(self):
        self.dir = tempfile.mkdtemp(prefix="snowglob-pg-", dir="/tmp")
        self.user = {"user": "postgres", "group": "postgres", "extra_groups": []} if os.getuid() == 0 else {}
        if self.user:
            shutil.chown(self.dir, "postgres")
        self.do("initdb", "-A", "trust", "-U", "postgres", "-D", f"{self.dir}/data")
        self.do("pg_ctl", "-w", "-D", f"{self.dir}/data", "-l", f"{self.dir}/log", "-o", f"-c listen_addresses= -k {self.dir}", "start")

    def do(self, tool, *args):
        subprocess.run([str(self.BIN / tool), *args], check=True, stdout=subprocess.DEVNULL, cwd="/", **self.user)

    def close(self):
        self.do("pg_ctl", "-m", "immediate", "-D", f"{self.dir}/data", "stop")
        shutil.rmtree(self.dir, ignore_errors=True)


def until(what, timeout=10):
    end = time.monotonic() + timeout
    while not (r := what()):
        assert time.monotonic() < end, "timed out"
        time.sleep(0.05)
    return r
