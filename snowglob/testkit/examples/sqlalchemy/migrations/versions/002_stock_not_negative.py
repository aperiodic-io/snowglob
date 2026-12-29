from alembic import op

revision, down_revision = "002", "001"


def upgrade():
    op.create_check_constraint("stock_not_negative", "products", "stock >= 0")


def downgrade():
    op.drop_constraint("stock_not_negative", "products")
