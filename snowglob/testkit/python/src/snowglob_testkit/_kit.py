from __future__ import annotations

import os
import subprocess
from dataclasses import replace
from typing import Optional

from ._base import Backend, Fork, SeedError, SeedGone, TestkitError
from ._config import Config

HELP = """There is no database server to fork from. Set one of these:
  TESTKIT_PG_URL=postgresql://postgres@localhost/postgres    any Postgres from 13 on; the user must be allowed to create databases
  SNOWGLOB_URL=http://127.0.0.1:8787 SNOWGLOB_API_KEY=mote_...       a snowglob server"""


def connect(config: Config) -> Backend:
    pg, snowglob = os.environ.get("TESTKIT_PG_URL"), os.environ.get("SNOWGLOB_URL")
    kind = os.environ.get("TESTKIT_BACKEND") or config.backend
    if kind not in ("auto", "snowglob", "template"):
        raise TestkitError(f"TESTKIT_BACKEND is '{kind}' but must be one of: auto, snowglob, template.")
    if kind == "auto":
        kind = "snowglob" if snowglob else "template" if pg else ""
    if kind == "template" and pg:
        from ._template import TemplateBackend
        return TemplateBackend(pg)
    if kind == "snowglob" and snowglob:
        from ._snowglob import SnowglobBackend
        return SnowglobBackend(config.image)
    if kind:
        missing = "TESTKIT_PG_URL" if kind == "template" else "SNOWGLOB_URL"
        raise TestkitError(f"The backend is to be '{kind}' but {missing} is not set.\n{HELP}")
    raise TestkitError(HELP)


class Testkit:
    """Builds the seed if need be and hands out forks of it. Threads may share one."""

    __test__ = False

    def __init__(self, config: Config, backend: Optional[Backend] = None) -> None:
        self.config = config
        self.backend = backend or connect(config)
        self._seed: Optional[str] = None
        self._failed: Optional[SeedError] = None

    def seed(self, rebuild: bool = False) -> str:
        """Name of the seed for the present schema, built now if there is none yet."""
        if self._failed:
            raise SeedError(f"No database, because the seed command failed before: {str(self._failed).splitlines()[0]}")
        if self._seed is None or rebuild:
            name = self.config.seed_name(self.backend.identity)
            if rebuild:
                self.backend.drop(name)
            if not self.backend.has(name):
                with self.backend.lock(name):
                    if not self.backend.has(name):
                        try:
                            self.backend.build(name, self._fill)
                        except SeedError as e:
                            self._failed = e
                            raise
                        self.backend.prune(self.config.project_id, self.config.keep_seeds)
            self._seed = name
        return self._seed

    def fork(self, keep: bool = False) -> Fork:
        """A new database. With `keep` it outlives this process until `with-fork --clean`."""
        for _ in range(3):
            try:
                return self._address(self.backend.fork(self.seed(), keep))
            except SeedGone:  # pruned or cleaned by somebody else
                self._seed = None
        raise TestkitError("The seed disappears as soon as it has been built. Is something deleting it?")

    def _address(self, f: Fork) -> Fork:
        url = f.format(self.config.url)
        env = {"PGHOST": f.host, "PGPORT": str(f.port), "PGUSER": f.user, "PGPASSWORD": f.password, "PGDATABASE": f.database}
        return replace(f, url=url, env={**env, **{name: url for name in self.config.env}})

    def _fill(self, f: Fork) -> None:
        if not self.config.seed:
            return
        p = subprocess.run(self.config.seed, shell=True, cwd=self.config.root, env={**os.environ, **self._address(f).env},
                           stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        if p.returncode:
            tail = p.stdout.decode("utf-8", "replace").strip().splitlines()[-40:]
            how = f"exit code {p.returncode}" if p.returncode > 0 else f"signal {-p.returncode}"
            raise SeedError("\n".join([f"The seed command failed with {how}: {self.config.seed}",
                                       f"  directory: {self.config.root}", *(f"  | {line}" for line in tail)]))

    def drop(self, fork: Fork) -> None:
        self.backend.drop(fork.name)

    def reap(self) -> int:
        """Delete the forks of processes that are gone."""
        return self.backend.reap()

    def clean(self) -> int:
        """Delete this project's seeds, kept forks, and what dead processes left."""
        self._seed = None
        return self.backend.reap() + self.backend.clean(self.config.project_id)

    def close(self) -> None:
        self.backend.close()
