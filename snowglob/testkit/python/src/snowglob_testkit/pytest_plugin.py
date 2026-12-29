"""Fixtures `database_url` and `db_fork`. Does nothing in projects without settings that do not ask for a fixture."""
from __future__ import annotations

import os
from typing import Any, Dict, Iterator, List, Optional

import pytest

from ._base import Fork, TestkitError
from ._config import load
from ._kit import Testkit

_failed = pytest.StashKey[bool]()
_forks = pytest.StashKey[Dict[str, Fork]]()
_state = pytest.StashKey["_State"]()

# Code that uses the variable without asking for a fork must not reach the database that the shell happens to name.
NOWHERE = "postgresql://nobody:x@127.0.0.1:1/ask-for-the-database_url-fixture"


class _State:
    """One per process."""

    def __init__(self, start: str, reseed: bool, keep: bool) -> None:
        self.config = load(start)
        self.reseed, self.keep = reseed, keep
        self._kit: Optional[Testkit] = None
        self.worker_fork: Optional[Fork] = None
        self.saved: Dict[str, Optional[str]] = {}

    @property
    def kit(self) -> Testkit:
        if self._kit is None:
            kit = Testkit(self.config)
            kit.reap()
            if self.reseed and "PYTEST_XDIST_WORKER" not in os.environ:
                kit.seed(rebuild=True)
            self._kit = kit
        return self._kit

    def for_worker(self) -> Fork:
        if self.worker_fork is None:
            self.worker_fork = self.kit.fork(self.keep)
        return self.worker_fork

    def setenv(self, env: Dict[str, str]) -> None:
        for k, v in env.items():
            self.saved.setdefault(k, os.environ.get(k))
            os.environ[k] = v

    def close(self) -> None:
        for k, old in self.saved.items():
            os.environ.pop(k, None) if old is None else os.environ.__setitem__(k, old)
        if self._kit is not None:
            if self.worker_fork and not self.keep:
                self._kit.drop(self.worker_fork)
            self._kit.reap()  # also what crashed workers left
            self._kit.close()


def pytest_addoption(parser: pytest.Parser) -> None:
    g = parser.getgroup("snowglob-testkit", "forked databases")
    g.addoption("--keep-db", action="store_true", help="keep the databases of failed tests and print their addresses; "
                "`with-fork --clean` deletes them")
    g.addoption("--reseed-db", action="store_true", help="build the seed again even if nothing has changed")


@pytest.hookimpl(tryfirst=True)
def pytest_load_initial_conftests(early_config: pytest.Config, args: List[str]) -> None:
    # This early because a conftest may import the application, and that may read DATABASE_URL.
    ns = early_config.known_args_namespace
    try:
        state = early_config.stash[_state] = _State(str(early_config.rootpath), ns.reseed_db, ns.keep_db)
        if not state.config.source:
            return
        # The process that distributes tests to others runs none.
        controller = "PYTEST_XDIST_WORKER" not in os.environ and (getattr(ns, "numprocesses", None) or getattr(ns, "tx", None))
        idle = ns.help or ns.version or ns.collectonly or getattr(ns, "showfixtures", False) or getattr(ns, "markers", False)
        if state.config.scope == "worker" and not idle:
            if not controller:
                return state.setenv(state.for_worker().env)
            state.kit.seed()  # here, so that a mistake in it is reported once
        elif state.reseed and not idle:
            state.kit.seed()
        state.setenv({name: NOWHERE for name in state.config.env})
    except TestkitError as e:
        raise pytest.UsageError(str(e)) from None


@pytest.hookimpl(trylast=True)
def pytest_unconfigure(config: pytest.Config) -> None:
    state = config.stash.get(_state, None)
    if state:
        try:
            state.close()
        except TestkitError as e:
            print(f"snowglob-testkit: databases may be left behind; the next run deletes them. {e}")


@pytest.hookimpl(hookwrapper=True)
def pytest_runtest_makereport(item: pytest.Item, call: "pytest.CallInfo[None]") -> Iterator[None]:
    outcome: Any = yield
    report = outcome.get_result()
    if report.failed:
        item.stash[_failed] = True
        forks = item.stash.get(_forks, {})
        if item.config.stash[_state].keep:
            for f in forks.values():
                report.sections.append(("database, kept", f.url))


def _worker(config: pytest.Config) -> Fork:
    try:
        return config.stash[_state].for_worker()
    except TestkitError as e:
        pytest.fail(str(e), pytrace=False)


@pytest.fixture(scope="session")
def worker_db_fork(pytestconfig: pytest.Config) -> Fork:
    """The one database of this process, or of this pytest-xdist worker."""
    return _worker(pytestconfig)


@pytest.fixture
def db_fork(request: pytest.FixtureRequest) -> Iterator[Fork]:
    """A freshly seeded database for this test alone. With the setting `scope = "worker"`, that of the worker.

    DATABASE_URL and the PG* variables name it as long as the test runs."""
    state = request.config.stash[_state]
    node = request.node
    if state.config.scope == "worker":
        fork = _worker(request.config)
        node.stash[_forks] = {fork.name: fork}
        yield fork
        return
    try:
        fork = state.kit.fork(state.keep)
    except TestkitError as e:
        pytest.fail(str(e), pytrace=False)
    try:
        node.stash[_forks] = {fork.name: fork}
        with pytest.MonkeyPatch.context() as m:
            for k, v in fork.env.items():
                m.setenv(k, v)
            yield fork
    finally:
        if not (state.keep and node.stash.get(_failed, False)):
            state.kit.drop(fork)


@pytest.fixture
def database_url(db_fork: Fork) -> str:
    """Address of `db_fork`, in the format of the setting `url`."""
    return db_fork.url
