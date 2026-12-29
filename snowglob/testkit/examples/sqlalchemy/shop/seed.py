import os

from sqlalchemy import create_engine
from sqlalchemy.orm import Session

from .models import Product

if __name__ == "__main__":
    with Session(create_engine(os.environ["DATABASE_URL"])) as s:
        s.add_all(Product(name=f"product {i}", stock=i) for i in range(1, 1001))
        s.commit()
