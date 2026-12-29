-- Reports over the whole seed, plus a procedural loop that does not depend on it.
--check
SELECT c.country, date_trunc('month', o.placed AT TIME ZONE 'UTC') m, count(DISTINCT o.id), sum(i.qty * i.price) FROM customers c JOIN orders o ON o.customer_id = c.id JOIN order_items i ON i.order_id = o.id GROUP BY 1, 2 ORDER BY 1, 2 LIMIT 5;;
--check
SELECT id, r FROM (SELECT p.id, rank() OVER (ORDER BY sum(i.qty) DESC, p.id) r FROM products p JOIN order_items i ON i.product_id = p.id GROUP BY p.id) x WHERE r <= 3 ORDER BY r;;
--check
SELECT attrs->>'color', count(*), md5(string_agg(sku, ',' ORDER BY sku)) FROM products GROUP BY 1 ORDER BY 1;;
DO $$ DECLARE k int; s bigint := 0; BEGIN FOR k IN 1..5000 LOOP INSERT INTO orders(customer_id, placed, status) VALUES (1 + k % 100, '2026-12-24', 'loop'); SELECT s + stock INTO s FROM products WHERE id = 1 + k % 100; END LOOP; END $$;;
--check
SELECT count(*) FROM orders WHERE status = 'loop';;
