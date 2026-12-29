from shop import orders


def test_csv():
    rows = orders.load_csv("data/orders.csv")
    assert len(rows) == 2000 and rows[0][0] == 1


def test_totals():
    assert set(orders.totals_by_status()) == {"cancelled", "new", "paid", "shipped"}


def test_count():
    assert orders.query("select count(*) from orders") == [["10000"]]
