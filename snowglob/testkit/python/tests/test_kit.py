"""The library itself, in this process."""
import multiprocessing
import threading

import psycopg
import pytest
from conftest import REAL

from snowglob_testkit import Testkit, TestkitError, load


@pytest.fixture
def kit(here):
    k = Testkit(load(here.dir))
    yield k
    k.close()


def _child(kit, q):
    f = kit.fork()
    q.put(f.name)
    kit.drop(f)


def test_threads_and_child_processes(kit, project):
    forks = []
    ts = [threading.Thread(target=lambda: forks.append(kit.fork())) for _ in range(8)]
    [t.start() for t in ts], [t.join() for t in ts]
    assert len({f.name for f in forks}) == 8
    ctx = multiprocessing.get_context("fork")
    q = ctx.Queue()
    p = ctx.Process(target=_child, args=(kit, q))
    p.start()
    assert q.get(timeout=30) not in {f.name for f in forks}
    p.join()
    # The child had our connection in its hands. We must still own what we made.
    assert Testkit(kit.config).reap() == 0 and len(project.names()) == 8
    [kit.drop(f) for f in forks]


def test_lost_connection_to_the_server(kit, project, request):
    if project.kind != "template":
        pytest.skip("snowglob keeps no connection")
    f = kit.fork()
    request.getfixturevalue("pg").sql("select pg_terminate_backend(pid) from pg_stat_activity where application_name = 'snowglob-testkit'")
    g = kit.fork()
    other = Testkit(kit.config)
    assert other.reap() == 0, "the owner number was taken again"
    [kit.drop(x) for x in (f, g)]
    other.close()


def test_server_that_cannot_fork(project, request, monkeypatch):
    if project.kind != "snowglob" or REAL:
        pytest.skip("needs the fake server")
    from fake_server import Fail, Handler
    def refuse(self, x, _): raise Fail(405, "method not allowed")
    monkeypatch.setattr(Handler, "op_post_fork", refuse)
    out = project.run("with-fork", "--", "true", status=125)
    assert "cannot fork machines" in out and "TESTKIT_PG_URL" in out


def test_other_computers(kit, project, monkeypatch):
    """A fork of a process that we cannot look up is only deleted after a day."""
    if project.kind != "snowglob":
        pytest.skip("locks work across computers")
    from snowglob_testkit import _snowglob
    f = kit.fork()
    with monkeypatch.context() as m:
        m.setattr(_snowglob, "_host", lambda: "00000000")
        assert kit.reap() == 0
        m.setattr(_snowglob, "DAY", -1)
        assert kit.reap() == 1
    kit.drop(f)


def test_url_quoting(kit):
    from snowglob_testkit import Fork
    f = Fork("n", "::1", 5, "a@b", "p/w:%", "d b")
    assert f.format() == "postgresql://a%40b:p%2Fw%3A%25@[::1]:5/d%20b"
    assert "p/w" not in repr(f)


def test_real_isolation(kit, project):
    a, b = kit.fork(), kit.fork()
    with psycopg.connect(a.url) as x, psycopg.connect(b.url) as y:
        x.execute("alter table t add column c int; update t set c = 1")
        assert y.execute("select count(*) from information_schema.columns where table_name = 't'").fetchone()[0] == 1
    kit.drop(a), kit.drop(b)
    with pytest.raises(TestkitError):
        load(project.dir, scope="nope")
