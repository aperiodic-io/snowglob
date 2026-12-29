import sqlalchemy as sa
from alembic import op

revision, down_revision = "001", None


def upgrade():
    op.create_table("products", sa.Column("id", sa.Integer, primary_key=True), sa.Column("name", sa.Text, nullable=False),
                    sa.Column("stock", sa.Integer, nullable=False))


def downgrade():
    op.drop_table("products")
