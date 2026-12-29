"""Only for pytest: tests that have a database of their own."""
import threading

import pytest
from django.db import connection

from shop.models import Product, order


@pytest.mark.django_db
def test_as_always():
    assert order(10, 3) == 7


def _order():
    order(1000, 1)
    connection.close()


def test_two_customers_at_once(forked_db):
    ts = [threading.Thread(target=_order) for _ in range(10)]
    [t.start() for t in ts], [t.join() for t in ts]
    assert Product.objects.get(pk=1000).stock == 990
    Product.objects.all().delete()


def test_the_next_one_is_untouched(forked_db):
    assert Product.objects.get(pk=1000).stock == 1000
    assert Product.objects.create(name="x", stock=1).pk == 1001, "sequences are as the seed left them"
