"""The code under test. It commits, as real code does."""


def order(db, product, n):
    with db.transaction():
        db.execute("update products set stock = stock - %s where id = %s", (n, product))
        return db.execute("insert into orders (product, n) values (%s, %s) returning id", (product, n)).fetchone()[0]


def stock(db, product):
    return db.execute("select stock from products where id = %s", (product,)).fetchone()[0]


def rename_stock(db):
    """A migration."""
    db.execute("alter table products rename column stock to available")
