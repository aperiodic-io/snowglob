from sqlalchemy import Engine
from sqlalchemy.orm import Session

from .models import Product


def order(engine: Engine, product: int, n: int) -> int:
    """Take n pieces out of stock; returns what is left. Commits, and locks the row until then."""
    with Session(engine) as s, s.begin():
        p = s.get_one(Product, product, with_for_update=True)
        p.stock -= n
        s.flush()
        return p.stock
