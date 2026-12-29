"""Every test runs against plain Postgres and against snowglob: the fake one, or a real one with TESTKIT_REAL_SNOWGLOB=1,
SNOWGLOB_URL and SNOWGLOB_API_KEY. The plugin under test runs in processes of its own."""
from __future__ import annotations

import json
import os
import re
import signal
import subprocess
import sys
import time
from pathlib import Path
from typing import Any, Callable

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "devserver"))
from servers import LocalPostgres, PgFake  # noqa: E402

REAL = {k: os.environ[k] for k in ("SNOWGLOB_URL", "SNOWGLOB_API_KEY")} if os.environ.get("TESTKIT_REAL_SNOWGLOB") else None
BIN = Path(sys.executable).parent
FORK = r"tk[fbk]_"


@pytest.fixture(scope="session")
def pg():
    p = LocalPostgres()
    yield p
    p.stop()


@pytest.fixture(scope="session")
def fake(pg):
    with PgFake(pg) as f:
        yield f


class Project:
    """A directory with a schema, and ways to run things in it."""

    def __init__(self, dir: Path, kind: str, env: dict, names: Callable[[], list]) -> None:
        self.dir, self.kind, self._names = dir, kind, names
        self.env = {k: v for k, v in os.environ.items()
                    if not re.match("PYTEST_|SNOWGLOB_|TESTKIT_|PG[A-Z]|DATABASE_URL|COV_", k)}
        self.env.update(env, PATH=f"{BIN}:{os.environ['PATH']}", PYTHONDONTWRITEBYTECODE="1", NO_COLOR="1")
        # The command writes a line each time, so that tests can count.
        self.write("schema.sql", "create table t as select g id from generate_series(1, 100) g;")
        self.settings()

    def settings(self, **s: Any) -> None:
        base = {"seed": "echo seeded >> seeds.log && psql -Xqv ON_ERROR_STOP=1 -f schema.sql", "inputs": ["schema.sql"],
                "project": self.dir.name + self.kind}
        self.write("snowglob-testkit.json", json.dumps({**base, **s}))

    def write(self, name: str, text: str) -> None:
        p = self.dir / name
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text)

    @property
    def seeds(self) -> int:
        p = self.dir / "seeds.log"
        return p.read_text().count("seeded") if p.exists() else 0

    def names(self, pattern: str = FORK) -> list:
        """Databases that exist now. The default pattern leaves out seeds."""
        return [n for n in self._names() if re.match(pattern, n)]

    def start(self, *cmd: str, **env: str) -> subprocess.Popen:
        return subprocess.Popen(cmd, cwd=self.dir, env={**self.env, **env}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                text=True, start_new_session=True)

    def run(self, *cmd: str, status: int = 0, **env: str) -> str:
        p = self.start(*cmd, **env)
        try:
            out, _ = p.communicate(timeout=90)
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
            raise AssertionError(f"{cmd} hangs:\n{p.communicate()[0]}") from None
        assert p.returncode == status, f"{cmd} ended with {p.returncode}:\n{out}"
        return out

    def pytest(self, *args: str, status: int = 0, **env: str) -> str:
        return self.run("pytest", "-q", "-p", "no:cacheprovider", *args, status=status, **env)


@pytest.fixture(params=["template", "snowglob"])
def project(request, tmp_path):
    kind = request.param
    if kind == "template":
        pg = request.getfixturevalue("pg")
        env = {"TESTKIT_PG_URL": pg.url}
        names = lambda: pg.sql("select datname from pg_database").splitlines()  # noqa: E731
    else:
        from snowglob import Snowglob
        if REAL:
            env = dict(REAL)
        else:
            f = request.getfixturevalue("fake")
            env = {"SNOWGLOB_URL": f.url, "SNOWGLOB_API_KEY": f.secret}
        m = Snowglob(env["SNOWGLOB_URL"], env["SNOWGLOB_API_KEY"])
        names = lambda: [s.session_id for s in m.machines()]  # noqa: E731
    p = Project(tmp_path, kind, env, names)
    assert not p.names(), "left by an earlier test"
    yield p
    p.run("with-fork", "--clean")
    assert not p.names(), "still there after --clean"


@pytest.fixture
def here(project, monkeypatch):
    """The project's servers, and only those, for the testkit in this process."""
    for k in list(os.environ):
        if k.startswith(("SNOWGLOB_", "TESTKIT_")):
            monkeypatch.delenv(k)
    for k, v in project.env.items():
        if k.startswith(("SNOWGLOB_", "TESTKIT_")):
            monkeypatch.setenv(k, v)
    return project


def eventually(what: Callable[[], Any], limit: float = 30) -> Any:
    end = time.monotonic() + limit
    while not (r := what()):
        assert time.monotonic() < end, "waited in vain"
        time.sleep(0.03)
    return r
