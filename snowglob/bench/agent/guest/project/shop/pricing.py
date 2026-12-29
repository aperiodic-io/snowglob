"""Prices are in cents."""

TIERS = [(100_000, 15), (50_000, 10), (10_000, 5)]


def discount_percent(total):
    for limit, percent in TIERS:
        if total > limit:
            return percent
    return 0


def price(total):
    return total - total * discount_percent(total) // 100
