"""Servers for testing the testkit itself, without snowglob:

    python3 servers.py                      a temporary Postgres and a fake snowglob on top of it; prints their variables

The fake is sdk/conformance/fake_server.py, whose machines hold no processes across a fork. Here each machine of a
template other than "default" has a Postgres: a port that leads to a database of its own on the one local server.
Forking copies that database. NOT A SANDBOX, like the original."""
from __future__ import annotations

import os
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent.parent / "sdk" / "conformance"))
import fake_server  # noqa: E402
from fake_server import Fail, Fake, Machine  # noqa: E402


class LocalPostgres:
    """A throwaway cluster. initdb refuses to run as root, so root becomes `postgres` for it."""

    def __init__(self) -> None:
        self.bin = shutil.which("initdb") and Path(shutil.which("initdb") or "").parent or max(
            Path("/usr/lib/postgresql").glob("*/bin"), key=lambda p: float(p.parent.name), default=None)
        if not self.bin:
            raise SystemExit("no Postgres server found: install it or put initdb on the PATH")
        self.dir = Path(tempfile.mkdtemp(prefix="testkit-pg-", dir="/dev/shm" if os.path.isdir("/dev/shm") else None))
        self.user = "postgres" if os.getuid() == 0 else None
        if self.user:
            shutil.chown(self.dir, self.user)
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            self.port = s.getsockname()[1]
        self.run("initdb", "-D", str(self.dir / "data"), "-U", "postgres", "-A", "trust", "--no-sync", "-E", "UTF8")
        self.run("pg_ctl", "-D", str(self.dir / "data"), "-l", str(self.dir / "log"), "-w", "-o",
                 f"-p {self.port} -k {self.dir} -c fsync=off -c max_connections=300", "start")
        self.url = f"postgresql://postgres@127.0.0.1:{self.port}/postgres"

    def run(self, tool: str, *args: str) -> None:
        r = subprocess.run([str(self.bin / tool), *args], user=self.user, cwd="/", stdout=subprocess.PIPE,
                           stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL) if tool == "initdb" else subprocess.run(
                               [str(self.bin / tool), *args], user=self.user, cwd="/", stdout=subprocess.DEVNULL,
                               stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL)
        if r.returncode:
            raise SystemExit(f"{tool}: {(r.stdout or b'').decode()}{(self.dir / 'log').read_text() if (self.dir / 'log').exists() else ''}")

    def sql(self, q: str, db: str = "postgres") -> str:
        r = subprocess.run(["psql", "-XAtqc", q, f"postgresql://postgres@127.0.0.1:{self.port}/{db}"], capture_output=True, text=True)
        if r.returncode:
            raise RuntimeError(r.stderr)
        return r.stdout.strip()

    def stop(self) -> None:
        self.run("pg_ctl", "-D", str(self.dir / "data"), "-m", "immediate", "stop")
        shutil.rmtree(self.dir, ignore_errors=True)


class Port:
    """Forwards connections to one database, whatever database and user the client names. No passwords."""

    def __init__(self, target: int, database: str) -> None:
        self.target, self.database = target, database
        self.listener = socket.create_server(("127.0.0.1", 0), backlog=128)
        self.port = self.listener.getsockname()[1]
        self.open: set[socket.socket] = set()
        threading.Thread(target=self.accept, daemon=True).start()

    def accept(self) -> None:
        while True:
            try:
                c, _ = self.listener.accept()
            except OSError:
                return
            threading.Thread(target=self.serve, args=(c,), daemon=True).start()

    def serve(self, c: socket.socket) -> None:
        up = None
        try:
            self.open.add(c)
            while True:
                n, code = struct.unpack("!II", c.recv(8, socket.MSG_WAITALL))
                rest = c.recv(n - 8, socket.MSG_WAITALL) if n > 8 else b""
                if code in (80877103, 80877104):  # TLS, GSS: no
                    c.sendall(b"N")
                    continue
                break
            if code == 80877102:  # cancel
                with socket.create_connection(("127.0.0.1", self.target)) as s:
                    s.sendall(struct.pack("!II", n, code) + rest)
                return
            w = rest.rstrip(b"\0").split(b"\0")
            params = {**dict(zip(w[::2], w[1::2])), b"database": self.database.encode(), b"user": b"postgres"}
            body = b"".join(k + b"\0" + v + b"\0" for k, v in params.items()) + b"\0"
            up = socket.create_connection(("127.0.0.1", self.target))
            up.sendall(struct.pack("!II", len(body) + 8, code) + body)
            threading.Thread(target=self.pump, args=(up, c), daemon=True).start()
            self.pump(c, up)
        except (OSError, struct.error):
            pass
        finally:
            self.open.discard(c)
            c.close()

    @staticmethod
    def pump(a: socket.socket, b: socket.socket) -> None:
        try:
            while data := a.recv(65536):
                b.sendall(data)
        except OSError:
            pass
        for s in (a, b):
            try:
                s.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def close(self) -> None:
        self.listener.close()
        for c in list(self.open):
            try:
                c.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass


class PgFake(Fake):
    """`refuse[path_suffix]` holds statuses to answer the next matching requests with."""

    def __init__(self, pg: LocalPostgres, **o: object) -> None:
        super().__init__(**o)  # type: ignore[arg-type]
        self.pg, self.ports, self.serial, self.pg_lock = pg, {}, 0, threading.Lock()
        self.log: list[str] = []

    def database(self, m: Machine, template: str | None) -> None:
        with self.pg_lock:
            self.serial += 1
            name = f"fake_{os.getpid()}_{self.serial}"
        if template:
            self.pg.sql(f"SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '{template}' AND backend_type = 'client backend'")
        for _ in range(50):
            try:
                self.pg.sql(f"CREATE DATABASE {name}" + (f" TEMPLATE {template}" if template else ""))
                break
            except RuntimeError as e:
                if "being accessed" not in str(e):
                    raise
        self.ports[m.id] = Port(self.pg.port, name)

    def make(self, id, b):  # type: ignore[no-untyped-def]
        m, new = super().make(id, b)
        return m, new

    def fork(self, m, b):  # type: ignore[no-untyped-def]
        self.log.append(f"fork {m.id} {b.get('session_id')}")
        r = super().fork(m, b)
        if m.id in self.ports:
            new = self.machines[r["session_id"]]
            self.database(new, self.ports[m.id].database)
            r["services"] = [{"port": 5432, "tap_port": self.ports[new.id].port, "bind_addr": "127.0.0.1"}]
        return r

    def remove(self, id):  # type: ignore[no-untyped-def]
        r = super().remove(id)
        p = self.ports.pop(id, None)
        if p:
            p.close()
            self.pg.sql(f"DROP DATABASE IF EXISTS {p.database} WITH (FORCE)")
        return r


def _exec(self, b, emit, t0):  # type: ignore[no-untyped-def]
    """The commands with which the testkit starts Postgres in the machine, and the answers it would get."""
    srv = self.srv
    if isinstance(srv, PgFake) and self.template != "default":
        if "docker-entrypoint.sh" in b["command"]:
            srv.log.append(f"boot {self.id}")
            srv.database(self, None)
        b = {**b, "command": ":"}
    return _original(self, b, emit, t0)


def _services(self):  # type: ignore[no-untyped-def]
    p = getattr(self.srv, "ports", {}).get(self.id)
    return {5432: []} if p else _original_services(self)


def _op_get_services(self, x, a):  # type: ignore[no-untyped-def]
    r = _original_op(self, x, a)
    p = getattr(self.server, "ports", {}).get(x.id)
    for s in r["services"]:
        s["tap_port"] = p.port if p else s["tap_port"]
    return r


_original, Machine.exec = Machine.exec, _exec
_original_services, Machine.services = Machine.services, _services
_original_op, fake_server.Handler.op_get_services = fake_server.Handler.op_get_services, _op_get_services


def main() -> None:
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
    pg = LocalPostgres()
    try:
        with PgFake(pg) as f:
            print(f"TESTKIT_PG_URL={pg.url}\nSNOWGLOB_URL={f.url}\nSNOWGLOB_API_KEY={f.secret}", flush=True)
            while True:
                time.sleep(3600)
    except (KeyboardInterrupt, SystemExit):
        pass
    finally:
        pg.stop()


if __name__ == "__main__":
    main()
