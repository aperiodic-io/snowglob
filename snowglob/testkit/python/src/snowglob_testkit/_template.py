"""Any Postgres server, by CREATE DATABASE ... TEMPLATE.

Each process holds an advisory lock for as long as its connection lives. The forks it makes carry the number of
that lock, so whoever finds the lock free knows that the owner is gone, on whatever computer it ran."""
from __future__ import annotations

import os
import secrets
import threading
import time
from contextlib import contextmanager
from typing import Any, Callable, Iterator, List, Optional, Sequence, Tuple

from ._base import Fork, SeedGone, TestkitError

OWNER, BUILD = 0x746B66, 0x746B73  # first halves of the lock numbers
_inherited: List[Any] = []  # connections of a parent process: closing them here would end them there


def _driver() -> Any:
    try:
        import psycopg
        return psycopg
    except ImportError:
        pass
    try:
        import psycopg2
        return psycopg2
    except ImportError:
        raise TestkitError("Plain Postgres as a backend needs a driver: pip install 'psycopg[binary]' (or psycopg2-binary).") from None


def _code(e: BaseException) -> str:
    return getattr(e, "sqlstate", None) or getattr(e, "pgcode", None) or ""


class TemplateBackend:
    def __init__(self, url: str) -> None:
        self._url, self._pg = url, _driver()
        self._turn = threading.RLock()
        self._db: Any = None
        self._pid = self._owner = 0
        self._open()
        db: Any = self._db
        info = db.info
        self._user, self._password = info.user, info.password or ""
        self.identity = f"template {self._user}"  # only the owner may copy a database
        self._host, self._port = info.host or "localhost", int(info.port)
        if self._host.startswith("/"):
            raise TestkitError(f"TESTKIT_PG_URL leads to the socket {self._host}. Many clients cannot use that in a URL; "
                               "give a host such as localhost.")
        version = int(self._sql("SHOW server_version_num")[0][0])
        if version < 130000:
            raise TestkitError(f"TESTKIT_PG_URL leads to Postgres {version // 10000}; 13 or later is needed.")
        # Copying files needs two checkpoints, which are only cheap if nothing waits for the disk. Measured: README.md.
        fast = version >= 150000 and self._sql("SHOW fsync")[0][0] == "off"
        self._strategy = " STRATEGY FILE_COPY" if fast else ""

    def _open(self) -> None:
        if self._db is not None and self._pid != os.getpid():
            _inherited.append(self._db)
            self._db, self._owner = None, 0
        if self._db is not None and not self._db.closed:
            return
        try:
            self._db = self._pg.connect(self._url, connect_timeout=10, application_name="snowglob-testkit",
                                        client_encoding="UTF8")  # else psycopg returns bytes from SQL_ASCII servers
        except self._pg.Error as e:
            raise TestkitError(f"Cannot connect to the server that TESTKIT_PG_URL names: {str(e).strip()}") from None
        self._db.autocommit = True
        self._pid = os.getpid()
        while True:
            # After a lost connection, take the old number again: our forks still carry it.
            self._owner = self._owner or 1 + secrets.randbelow(2**31 - 1)
            if self._run("SELECT pg_try_advisory_lock(%s, %s)", (OWNER, self._owner))[0][0]:
                return
            self._owner = 0

    def _run(self, sql: str, args: Optional[Sequence[Any]] = None) -> List[Tuple[Any, ...]]:
        with self._db.cursor() as c:
            c.execute(sql, args)
            return c.fetchall() if c.description else []

    def _sql(self, sql: str, args: Optional[Sequence[Any]] = None) -> List[Tuple[Any, ...]]:
        with self._turn:
            self._open()
            try:
                return self._run(sql, args)
            except self._pg.Error:
                if not self._db.closed:
                    raise
            self._open()  # the server closed the connection, perhaps long ago
            return self._run(sql, args)

    def has(self, seed: str) -> bool:
        r = self._sql("SELECT coalesce(shobj_description(oid, 'pg_database'), '') FROM pg_database WHERE datname = %s", (seed,))
        if r and time.time() - _used(r[0][0]) > 600:
            self._touch(seed)
        return bool(r)

    def _touch(self, seed: str) -> None:
        try:
            self._sql(f"COMMENT ON DATABASE {seed} IS 'snowglob-testkit seed, used {int(time.time())}'")
        except self._pg.Error:
            pass  # somebody else does the same right now

    @contextmanager
    def lock(self, seed: str) -> Iterator[None]:
        n = int(seed[-8:], 16) - 2**31
        while not self._sql("SELECT pg_try_advisory_lock(%s, %s)", (BUILD, n))[0][0]:
            time.sleep(0.1)
        try:
            yield
        finally:
            self._sql("SELECT pg_advisory_unlock(%s, %s)", (BUILD, n))

    def _address(self, name: str) -> Fork:
        return Fork(name, self._host, self._port, self._user, self._password, name)

    def _new(self, kind: str) -> str:
        with self._turn:
            self._open()
            return f"{kind}_{self._owner:08x}_{secrets.token_hex(4)}"

    def _create(self, name: str, template: str = "") -> None:
        try:
            self._sql(f"CREATE DATABASE {name}{template}")
        except self._pg.Error as e:
            if _code(e) == "42501":
                raise TestkitError(f"The user '{self._user}' of TESTKIT_PG_URL may not create databases. "
                                   f"As a superuser: ALTER ROLE \"{self._user}\" CREATEDB;") from None
            if _code(e) == "3D000":
                raise SeedGone from None
            raise TestkitError(f"CREATE DATABASE failed: {str(e).strip()}") from None

    def build(self, seed: str, fill: Callable[[Fork], None]) -> None:
        name = self._new("tkb")
        self._create(name)
        try:
            fill(self._address(name))
            # Nobody may be connected to a database that is renamed or copied.
            self._sql(f"ALTER DATABASE {name} ALLOW_CONNECTIONS false")
            deadline = time.monotonic() + 10
            while True:
                self._sql("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = %s AND backend_type = 'client backend'", (name,))
                try:
                    self._sql(f"ALTER DATABASE {name} RENAME TO {seed}")
                    break
                except self._pg.Error as e:
                    if _code(e) == "42P04":
                        return  # somebody else was faster
                    if _code(e) != "55006" or time.monotonic() > deadline:
                        raise TestkitError(f"The seeded database cannot be stored: {str(e).strip()}") from None
            self._touch(seed)
        finally:
            self.drop(name)

    def fork(self, seed: str, keep: bool) -> Fork:
        name = self._new("tkk" if keep else "tkf")
        self._create(name, f" TEMPLATE {seed}{self._strategy}")
        return self._address(name)

    def drop(self, name: str) -> None:
        self._sql(f"DROP DATABASE IF EXISTS {name} WITH (FORCE)")

    def _names(self, pattern: str) -> List[str]:
        """Databases that we may drop and nobody is connected to."""
        return [r[0] for r in self._sql(
            "SELECT datname FROM pg_database d WHERE datname ~ %s AND pg_has_role(datdba, 'USAGE') "
            "AND NOT EXISTS (SELECT FROM pg_stat_activity a WHERE a.datid = d.oid AND backend_type = 'client backend')", (pattern,))]

    def _drop_all(self, names: List[str]) -> int:
        n = 0
        for name in names:
            try:
                self._sql(f"DROP DATABASE {name}")
                n += 1
            except self._pg.Error:
                pass  # in use after all, or somebody else was faster
        return n

    def reap(self) -> int:
        # In this order: an owner takes its lock before it makes a fork.
        names = self._names("^tk[fb]_[0-9a-f]{8}_[0-9a-f]{8}$")
        if not names:
            return 0
        live = {r[0] for r in self._sql("SELECT objid::bigint FROM pg_locks WHERE locktype = 'advisory' AND objsubid = 2 "
                                        "AND classid = %s AND granted", (OWNER,))}
        return self._drop_all([n for n in names if int(n.split("_")[1], 16) not in live])

    def prune(self, project: str, keep: int) -> int:
        seeds = self._sql("SELECT datname, coalesce(shobj_description(oid, 'pg_database'), '') FROM pg_database "
                          "WHERE datname ~ %s", (f"^tks_{project}_",))
        old = sorted(((_used(c), n) for n, c in seeds), reverse=True)[keep:]
        return self._drop_all([n for used, n in old if used < time.time() - 3600])

    def clean(self, project: str) -> int:
        return self._drop_all(self._names(f"^(tkk_|tks_{project}_)"))

    def close(self) -> None:
        with self._turn:
            if self._db is not None and self._pid == os.getpid():
                self._db.close()
            self._db = None


def _used(comment: str) -> int:
    last = comment.rpartition(" ")[2]
    return int(last) if last.isdigit() else 0
