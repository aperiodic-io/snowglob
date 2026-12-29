import os

from alembic import context
from sqlalchemy import create_engine

from shop.models import Base

engine = create_engine(os.environ["DATABASE_URL"])
with engine.connect() as c:
    context.configure(connection=c, target_metadata=Base.metadata)
    with context.begin_transaction():
        context.run_migrations()
