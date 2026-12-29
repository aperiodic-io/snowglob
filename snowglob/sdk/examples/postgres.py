# /// script
# dependencies = ["psycopg[binary]"]
# ///
"""Stock Postgres in a machine that sleeps between connections, and a migration that can be taken back.

The first run builds the template and the database. Later runs find the machine asleep and wake it.
"""
import time

import psycopg

from snowglob import Machine, Snowglob


def postgres(snowglob: Snowglob, id: str) -> Machine:
    """Open the database machine with this id, or make it."""
    snowglob.build_template("postgres-17", "postgres:17-alpine", size_mib=1024)  # returns at once if it exists
    # Anyone who can reach the port may log in. By default the server exposes it on loopback only.
    m = snowglob.machine(id, template="postgres-17", env={"POSTGRES_HOST_AUTH_METHOD": "trust"})
    if m.created:
        m.exec("docker-entrypoint.sh postgres > /var/log/postgres.log 2>&1 &", check=True)
        # The first start runs initdb with a server that only listens on a Unix socket.
        # And the port alone isn't enough: it opens a moment before Postgres lets anybody in.
        m.exec("until pg_isready -q -h 127.0.0.1; do sleep 0.05; done", timeout=120, check=True)
    return m


def connect(m: Machine) -> psycopg.Connection:
    host, port = m.wait_for_service(5432).address
    return psycopg.connect(host=host, port=port, user="postgres", autocommit=True, connect_timeout=30)


if __name__ == "__main__":
    with Snowglob() as snowglob:
        t = time.perf_counter()
        m = postgres(snowglob, "example-postgres")
        with connect(m) as db:
            print(f"{'created' if m.created else 'found'}, first connection after {time.perf_counter() - t:.2f} s")
            db.execute("create table if not exists visits (at timestamptz default now(), who text)")
            db.execute("insert into visits (who) values ('python')")
            n = db.execute("select count(*) from visits").fetchone()[0]
            print(n, "visits")

        # A machine is a value: remember it, damage it, go back. The running database goes along.
        m.branch("before migration")
        with connect(m) as db:
            db.execute("alter table visits drop column who")
            db.execute("truncate visits")
        m.checkout("before migration")
        with connect(m) as db:
            assert db.execute("select count(who) from visits").fetchone()[0] == n
            print("the migration is gone,", n, "visits are back")

        print("asleep:", m.park())
        t = time.perf_counter()
        with connect(m) as db:
            db.execute("select 1")
        print(f"woke up and answered in {(time.perf_counter() - t) * 1000:.1f} ms")
