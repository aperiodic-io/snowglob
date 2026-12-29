import pytest

from shop.pricing import discount_percent, price


@pytest.mark.parametrize("total,percent", [
    (0, 0), (1, 0), (9_999, 0), (10_000, 5), (10_001, 5), (49_999, 5),
    (50_000, 10), (50_001, 10), (99_999, 10), (100_000, 15), (100_001, 15), (10**9, 15),
])
def test_tiers(total, percent):
    assert discount_percent(total) == percent


@pytest.mark.parametrize("total", range(0, 200_000, 9_973))
def test_price_never_negative(total):
    assert 0 <= price(total) <= total


def test_price_rounds_down_the_discount():
    assert price(10_001) == 9_501
