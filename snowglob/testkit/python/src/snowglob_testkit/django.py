"""Django on forked databases: with pytest-django through the fixtures, with `manage.py test` through `ForkRunner`.

The seed command is usually `python manage.py migrate`. Settings must take the database from DATABASE_URL (or the
PG* variables), so that this command reaches the database it should fill."""
from __future__ import annotations

import json
import os
from contextlib import contextmanager
from typing import Any, Dict, Iterator, List

import pytest
from django.db import DEFAULT_DB_ALIAS, connections
from django.test.runner import DiscoverRunner, ParallelTestSuite, _init_worker

from ._base import Fork
from ._config import load
from ._kit import Testkit

_KEYS = {"NAME": "database", "HOST": "host", "PORT": "port", "USER": "user", "PASSWORD": "password"}


def _point(to: Dict[str, Any], alias: str) -> Dict[str, Any]:
    c = connections[alias]
    c.close()
    if hasattr(c, "close_pool"):
        c.close_pool()
    old = {k: c.settings_dict.get(k, "") for k in to}
    c.settings_dict.update(to)  # shared by the connections of all threads
    return old


def _settings(f: Fork) -> Dict[str, Any]:
    return {k: getattr(f, a) for k, a in _KEYS.items()}


@contextmanager
def connected_to(fork: Fork, alias: str = DEFAULT_DB_ALIAS) -> Iterator[Fork]:
    """Django's connection leads to the fork inside this block."""
    old = _point(_settings(fork), alias)
    try:
        yield fork
    finally:
        _point(old, alias)


@pytest.fixture(scope="session")
def django_db_setup(worker_db_fork: Fork, django_db_blocker: Any) -> Iterator[None]:
    """Replaces pytest-django's: a fork for each worker instead of a new database with all migrations.

    Import it in conftest.py. `django_db` works as always, in transactions that are rolled back."""
    with django_db_blocker.unblock(), connected_to(worker_db_fork):
        yield


@pytest.fixture
def forked_db(db_fork: Fork, django_db_blocker: Any) -> Iterator[Fork]:
    """A database for this test alone, instead of `django_db`: real commits, nothing to flush, sequences as seeded."""
    with django_db_blocker.unblock(), connected_to(db_fork):
        yield db_fork


FORKS = "SNOWGLOB_TESTKIT_DJANGO_FORKS"


def _init_forked_worker(counter: Any, *args: Any, **kw: Any) -> None:
    _init_worker(counter, *args, **kw)
    from django.test import runner
    _point(json.loads(os.environ[FORKS])[runner._worker_id - 1], DEFAULT_DB_ALIAS)


class _ForkSuite(ParallelTestSuite):  # type: ignore[misc]
    init_worker = _init_forked_worker


class ForkRunner(DiscoverRunner):  # type: ignore[misc]
    """TEST_RUNNER = "snowglob_testkit.django.ForkRunner": a fork for the run, or for each process of --parallel.

    Only the default database is forked."""

    parallel_test_suite = _ForkSuite

    def setup_databases(self, **_: Any) -> Any:
        kit = Testkit(load())
        kit.reap()
        forks: List[Fork] = []
        try:
            forks = [kit.fork(self.keepdb) for _ in range(max(1, self.parallel))]
        except BaseException:
            for f in forks:
                kit.drop(f)
            raise
        os.environ[FORKS] = json.dumps([_settings(f) for f in forks])
        old = _point(_settings(forks[0]), DEFAULT_DB_ALIAS)
        return kit, forks, old

    def teardown_databases(self, old_config: Any, **_: Any) -> None:
        kit, forks, old = old_config
        _point(old, DEFAULT_DB_ALIAS)
        for f in forks:
            if self.keepdb:
                self.log(f"kept {f.format()}")
            else:
                kit.drop(f)
        kit.close()


__all__ = ["ForkRunner", "connected_to", "django_db_setup", "forked_db"]
