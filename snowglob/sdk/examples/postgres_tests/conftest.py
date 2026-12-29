"""Each test gets a running Postgres of its own: a copy of one that was prepared once.

    ~/snowglob-venv/bin/pip install pytest 'psycopg[binary]'
    SNOWGLOB_API_KEY=... ~/snowglob-venv/bin/pytest -v examples/postgres_tests

The first run fetches postgres:17-alpine; POSTGRES_IMAGE takes another image, one from a registry of yours for example.
Copies pay where tests commit, change the schema or break the server. A suite that rolls each test back is fast already.
With pytest-xdist (-n 4) each worker prepares a database for itself.
"""
import os
import pathlib

import psycopg
import pytest

from snowglob import Snowglob

IMAGE = os.environ.get("POSTGRES_IMAGE", "postgres:17-alpine")
AT_ONCE = 16
SCHEMA = pathlib.Path(__file__).with_name("schema.sql")


def connect(machine):
    host, port = machine.wait_for_service(5432, timeout=60).address
    return psycopg.connect(host=host, port=port, user="postgres", autocommit=True, connect_timeout=30)


@pytest.fixture(scope="session")
def prepared():
    """The slow part, once: start the server, load the schema and the data."""
    with Snowglob() as snowglob:
        snowglob.build_template("postgres-tests", IMAGE, size_mib=1024)  # returns at once if it is there
        # Without a password: the port is open on this computer only.
        with snowglob.machine(template="postgres-tests", env={"POSTGRES_HOST_AUTH_METHOD": "trust"}) as m:
            m.exec("docker-entrypoint.sh postgres > /var/log/postgres.log 2>&1 &", check=True)
            # The port alone isn't enough: Postgres opens it a moment before it lets anybody in.
            m.exec("until pg_isready -q -h 127.0.0.1; do sleep 0.05; done", timeout=60, check=True)
            with connect(m) as db:
                db.execute(SCHEMA.read_text())
            yield m


@pytest.fixture(scope="session")
def copies(prepared):
    """Unused copies of the whole machine, server included. Many at once take hardly longer than one."""
    unused = []

    def take():
        if not unused:
            unused.extend(prepared.fork(AT_ONCE).machines)
        return unused.pop()

    yield take
    for m in unused:
        m.delete()


@pytest.fixture
def machine(copies):
    """One of them. It is thrown away after the test, whatever the test did to it."""
    with copies() as m:
        yield m


@pytest.fixture
def db(machine):
    with connect(machine) as db:
        yield db
