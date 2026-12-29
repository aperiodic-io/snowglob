from __future__ import annotations

from contextlib import AbstractContextManager
from dataclasses import dataclass, field
from typing import Callable, Dict, Protocol
from urllib.parse import quote

DEFAULT_URL = "postgresql://{user}:{password}@{host}:{port}/{database}"


class TestkitError(Exception):
    """Something the person running the tests has to know; the message says what to do."""

    __test__ = False  # not a test class, whatever pytest thinks of the name


class SeedError(TestkitError):
    """The seed command failed."""


class SeedGone(Exception):
    """The seed was deleted since we last saw it. Internal: it is built again."""


@dataclass(frozen=True)
class Fork:
    """A database of one's own."""

    name: str
    host: str
    port: int
    user: str
    password: str = field(repr=False)
    database: str
    #: In the format of the setting `url`.
    url: str = field(default="", repr=False)
    #: DATABASE_URL (or what the setting `env` names) and the PG* variables that libpq reads.
    env: Dict[str, str] = field(default_factory=dict, repr=False)

    def format(self, template: str = DEFAULT_URL) -> str:
        """The address in another format, such as `postgresql+asyncpg://{user}:{password}@{host}:{port}/{database}`."""
        host = f"[{self.host}]" if ":" in self.host else self.host
        return template.format(user=quote(self.user, safe=""), password=quote(self.password, safe=""), host=host,
                               port=self.port, database=quote(self.database, safe=""))


class Backend(Protocol):
    """Where databases come from. Names are chosen here and carry their owner, see `reap`."""

    #: What a seed depends on besides its command and files.
    identity: str

    def has(self, seed: str) -> bool: ...
    def lock(self, seed: str) -> AbstractContextManager[None]:
        """Keeps others from building the same seed. Only saves work: publishing is atomic anyway."""
    def build(self, seed: str, fill: Callable[[Fork], None]) -> None:
        """Publish a new seed under its name in one step, so that nobody ever sees half of one."""
    def fork(self, seed: str, keep: bool) -> Fork:
        """Raises SeedGone."""
    def drop(self, name: str) -> None: ...
    def reap(self) -> int:
        """Delete what processes left behind that no longer run. Never touches the forks of a live one."""
    def prune(self, project: str, keep: int) -> int:
        """Delete all but the `keep` most recently used seeds of a project, sparing those used within the hour."""
    def clean(self, project: str) -> int:
        """Delete kept forks and all seeds of a project."""
    def close(self) -> None: ...
