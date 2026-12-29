import threading

import pytest
from alembic import command
from alembic.config import Config
from sqlalchemy import func, inspect, select, text
from sqlalchemy.exc import IntegrityError
from sqlalchemy.orm import Session

from shop.models import Product
from shop.orders import order


def test_order(engine):
    assert order(engine, product=10, n=3) == 7


def test_nothing_is_left_of_other_tests(engine):
    assert order(engine, product=10, n=10) == 0
    with pytest.raises(IntegrityError):
        order(engine, product=10, n=1)


def test_two_customers_at_once(engine):
    """Needs real commits on two connections, which a rolled-back transaction around each test cannot offer."""
    ts = [threading.Thread(target=order, args=(engine, 1000, 1)) for _ in range(20)]
    [t.start() for t in ts], [t.join() for t in ts]
    with Session(engine) as s:
        assert s.get_one(Product, 1000).stock == 980


def test_downgrade_keeps_the_data(engine):
    """Migrations on seeded data, in either direction."""
    command.downgrade(Config("alembic.ini"), "001")  # env.py reads DATABASE_URL, which names this test's fork
    assert not inspect(engine).get_check_constraints("products")
    with engine.begin() as c:
        c.execute(text("update products set stock = -1 where id = 1"))
        assert c.scalar(select(func.count()).select_from(Product)) == 1000
    with pytest.raises(IntegrityError):
        command.upgrade(Config("alembic.ini"), "head")
