INSERT INTO customers (name, email)
SELECT 'customer ' || i, 'c' || i || '@example.com' FROM generate_series(1, 1000) i;

INSERT INTO orders (customer_id, total)
SELECT 1 + i % 1000, (i * 7919 % 100000) / 100.0 FROM generate_series(1, 5000) i;

-- Sets hint bits and collects statistics here, so that no fork has to.
VACUUM (ANALYZE);
