import psycopg
import pytest
import shop
from conftest import connect


def test_an_order_takes_from_the_stock(db):
    assert shop.order(db, 7, 4) == 1  # the first order: no other test has been here
    assert shop.stock(db, 7) == 6


def test_no_more_than_there_is(db):
    with pytest.raises(psycopg.errors.CheckViolation):
        shop.order(db, 7, 11)
    assert shop.stock(db, 7) == 10
    assert db.execute("select count(*) from orders").fetchone()[0] == 0


def test_the_migration_keeps_the_data(db):
    shop.rename_stock(db)
    assert db.execute("select sum(available) from products").fetchone()[0] == 200000


def test_an_empty_shop(db):
    db.execute("truncate products cascade")
    assert db.execute("select count(*) from products").fetchone()[0] == 0


def test_an_order_survives_a_crash_of_the_server(machine, db):
    shop.order(db, 7, 4)
    machine.exec("pkill -9 postgres; rm -f $PGDATA/postmaster.pid; docker-entrypoint.sh postgres > /var/log/again.log 2>&1 &", check=True)
    machine.exec("until pg_isready -q; do sleep 0.05; done", check=True)  # it recovers first
    with connect(machine) as again:
        assert shop.stock(again, 7) == 6


@pytest.mark.parametrize("n", range(20))
def test_each_starts_from_the_same_state(db, n):
    assert shop.order(db, 1, n % 10 + 1) == 1
