"""A snowglob server: one machine with a seeded, running Postgres, forked over HTTP.

The API has no lease that ends with a client, so a fork carries the computer, process and start time of its owner.
On that computer it is certain whether the owner still runs; elsewhere, a day without use has to do."""
from __future__ import annotations

import hashlib
import hmac
import os
import re
import secrets
import socket
import subprocess
import tempfile
from contextlib import contextmanager
from pathlib import Path
from typing import TYPE_CHECKING, Any, Callable, Dict, Iterator, List

from ._base import Fork, SeedGone, TestkitError

if TYPE_CHECKING:
    from snowglob import Machine, Snowglob

# Nothing here has to survive a crash of the guest. The server adds its own settings for Postgres images, such as jit = off.
SETTINGS = "fsync=off synchronous_commit=off full_page_writes=off"
DAY = 86400
FORK = re.compile(r"tk[fb]_([0-9a-f]{8})_(\d+)_(\w+)_[0-9a-f]{8}")


class SnowglobBackend:
    def __init__(self, image: str) -> None:
        try:
            from snowglob import Snowglob
        except ImportError:
            raise TestkitError("snowglob as a backend needs its Python client: pip install snowglob/sdk/python") from None
        what = f"snowglob {image}\n{SETTINGS}"
        # Known to whoever has the API key, and to nobody who only finds the port.
        self._password = hmac.new(os.environ.get("SNOWGLOB_API_KEY", "").encode(), what.encode(), "sha256").hexdigest()[:24]
        self.identity = f"{what}\n{hashlib.sha256(self._password.encode()).hexdigest()}"
        self._image = image
        self._snowglob: Snowglob = Snowglob()
        self._base = f"tks_base_{hashlib.sha256(self.identity.encode()).hexdigest()[:16]}"
        with _explained():
            self._snowglob.machines()

    def _id(self, kind: str) -> str:
        return f"{kind}_{_host()}_{os.getpid()}_{_started(os.getpid())}_{secrets.token_hex(4)}"

    def _fork(self, parent: str, name: str) -> Fork:
        # `Machine.fork` neither lets us choose the name nor returns the addresses; see API_NEEDS.md.
        from snowglob import NotFound
        from snowglob._sync import run  # type: ignore[attr-defined]
        from snowglob.types import Service
        core = self._snowglob._a._core
        try:
            r = run(core.json("POST", f"/v1/sessions/{parent}/fork", {"session_id": name}))
        except NotFound:
            raise SeedGone from None
        for s in r.get("services", ()):
            if s["port"] == 5432:
                return self._address(name, Service.parse(s, core.pool.host).address)
        return self._address(name, self._snowglob.machine(name).wait_for_service(5432).address)

    def _address(self, name: str, address: Any) -> Fork:
        return Fork(name, address[0], address[1], "app", self._password, "app")

    def has(self, seed: str) -> bool:
        from snowglob import NotFound
        with _explained():
            try:
                idle = self._snowglob.info(seed).idle_secs
            except NotFound:
                return False
            if idle > 3600:  # forking does not count as use, and `prune` goes by that
                self._snowglob.machine(seed).exec(":")
            return True

    @contextmanager
    def lock(self, seed: str) -> Iterator[None]:
        try:
            import fcntl
        except ImportError:  # Windows
            yield
            return
        d = Path(tempfile.gettempdir(), f"snowglob-testkit-{os.getuid()}")
        d.mkdir(mode=0o700, exist_ok=True)
        with open(d / f"{seed}.lock", "w") as f:
            fcntl.flock(f, fcntl.LOCK_EX)  # ends with this process, however that ends
            yield

    def _publish(self, builder: str, seed: str) -> None:
        from snowglob import Conflict
        try:
            self._fork(builder, seed)
        except Conflict:
            pass  # somebody else was faster

    def _boot(self) -> None:
        """An empty, running Postgres, shared by all projects on this server: `initdb` takes seconds."""
        name = self._id("tkb")
        template = "tk_" + re.sub(r"[^A-Za-z0-9_.-]", "_", self._image)[-60:]
        self._snowglob.build_template(template, self._image)
        m = self._snowglob.machine(name, template=template,
                               env={"POSTGRES_USER": "app", "POSTGRES_PASSWORD": self._password, "POSTGRES_DB": "app"})
        try:
            flags = " ".join(f"-c {s}" for s in SETTINGS.split())
            m.exec(f"docker-entrypoint.sh postgres {flags} > /var/log/postgres.log 2>&1 &", check=True)
            # The first start runs initdb with a server that only listens on a Unix socket.
            try:
                m.wait_for_service(5432, timeout=180)
                m.exec("until pg_isready -qh 127.0.0.1; do sleep 0.1; done; psql -qU app -c 'SELECT 1'", check=True, timeout=60)
            except Exception as e:
                log = m.exec("tail -20 /var/log/postgres.log").output
                raise TestkitError(f"{self._image} does not start on snowglob: {e}\n{log}") from None
            self._publish(name, self._base)
        finally:
            m.delete()

    def build(self, seed: str, fill: Callable[[Fork], None]) -> None:
        with _explained():
            if not self.has(self._base):
                with self.lock(self._base):
                    if not self.has(self._base):
                        self._boot()
            name = self._id("tkb")
            f = self._fork(self._base, name)
            try:
                fill(f)
                self._publish(name, seed)
            finally:
                self.drop(name)

    def fork(self, seed: str, keep: bool) -> Fork:
        with _explained():
            return self._fork(seed, self._id("tkk" if keep else "tkf"))

    def drop(self, name: str) -> None:
        with _explained():
            self._snowglob.delete(name)

    def _drop_all(self, names: List[str]) -> int:
        return sum(self._snowglob.delete(n) for n in names)

    def reap(self) -> int:
        with _explained():
            dead = []
            for s in self._snowglob.machines():
                m = FORK.fullmatch(s.session_id)
                if m and (_started(int(m[2])) != m[3] if m[1] == _host() else min(s.idle_secs, s.age_s) > DAY):
                    dead.append(s.session_id)
            return self._drop_all(dead)

    def prune(self, project: str, keep: int) -> int:
        with _explained():
            seeds = [s for s in self._snowglob.machines() if s.session_id.startswith(f"tks_{project}_")]
            old = sorted(seeds, key=lambda s: s.idle_secs)[keep:]
            return self._drop_all([s.session_id for s in old if s.idle_secs > 3600])

    def clean(self, project: str) -> int:
        with _explained():
            return self._drop_all([s.session_id for s in self._snowglob.machines()
                                   if s.session_id.startswith(("tkk_", f"tks_{project}_"))])

    def close(self) -> None:
        self._snowglob.close()


@contextmanager
def _explained() -> Iterator[None]:
    from snowglob import APIError, AuthError, SnowglobError, TransportError, Unsupported
    url = os.environ.get("SNOWGLOB_URL")
    try:
        yield
    except Unsupported:
        raise TestkitError(f"The snowglob server at {url} cannot fork machines. Use a newer one, or plain Postgres with "
                           "TESTKIT_PG_URL and \"backend\": \"template\".") from None
    except AuthError as e:
        raise TestkitError(f"The snowglob server at {url} refuses SNOWGLOB_API_KEY: {e}") from None
    except TransportError as e:
        raise TestkitError(f"Cannot reach the snowglob server at SNOWGLOB_URL={url}: {e}") from None
    except (APIError, SnowglobError) as e:
        raise TestkitError(f"The snowglob server at {url} reports: {e}") from None


def _host() -> str:
    """This computer since its last start and, in containers, this set of process numbers."""
    try:
        where = Path("/proc/sys/kernel/random/boot_id").read_text().strip() + os.readlink("/proc/self/ns/pid")
    except OSError:
        where = socket.gethostname()
    return hashlib.sha256(where.encode()).hexdigest()[:8]


_mine: Dict[int, str] = {}


def _started(pid: int) -> str:
    """When a process started, in some unit; '0' if there is none. Tells it from a later one with its number."""
    if pid in _mine:
        return _mine[pid]
    try:
        # The name in parentheses may contain anything.
        t = Path(f"/proc/{pid}/stat").read_text().rpartition(")")[2].split()
        out = "0" if t[0] in "ZX" else t[19]
    except OSError:
        if os.path.exists("/proc/self/stat"):
            return "0"
        r = subprocess.run(["ps", "-o", "lstart=", "-p", str(pid)], capture_output=True, text=True, env={**os.environ, "LC_ALL": "C"})
        text = " ".join(r.stdout.split())
        out = hashlib.sha256(text.encode()).hexdigest()[:8] if text else "0"
    if pid == os.getpid():
        _mine.clear()  # not our parent's, after a fork
        _mine[pid] = out
    return out
