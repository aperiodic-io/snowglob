-- One small integration test: 14 round trips, about ten rows written. Two foreign rows would show up in the check.
BEGIN;;
INSERT INTO customers(email, name, country, created) VALUES ('test-:i:-:r:@example.org', 'Test', 'DE', '2026-12-24');;
INSERT INTO orders(customer_id, placed, status) SELECT id, '2026-12-24', 'new' FROM customers WHERE email = 'test-:i:-:r:@example.org';;
INSERT INTO order_items SELECT o.id, l, 1 + l, 2, p.price FROM customers c JOIN orders o ON o.customer_id = c.id, generate_series(1, 3) l JOIN products p ON p.id = 1 + l WHERE c.email = 'test-:i:-:r:@example.org';;
UPDATE products SET stock = stock - 2 WHERE id IN (2, 3, 4);;
COMMIT;;
SELECT * FROM customers WHERE email = 'test-:i:-:r:@example.org';;
SELECT o.id, sum(i.qty * i.price) FROM orders o JOIN order_items i ON i.order_id = o.id WHERE o.customer_id = 7 GROUP BY o.id ORDER BY o.id;;
SELECT * FROM orders WHERE placed > '2026-02-01' ORDER BY placed LIMIT 20;;
SELECT * FROM products WHERE sku = 'SKU-42';;
UPDATE orders SET status = 'paid' WHERE customer_id = (SELECT id FROM customers WHERE email = 'test-:i:-:r:@example.org');;
SELECT c.country, count(*) FROM customers c WHERE c.id BETWEEN 10 AND 200 GROUP BY 1 ORDER BY 1;;
SELECT o.status, i.line, p.title FROM customers c JOIN orders o ON o.customer_id = c.id JOIN order_items i ON i.order_id = o.id JOIN products p ON p.id = i.product_id WHERE c.email = 'test-:i:-:r:@example.org' ORDER BY i.line;;
--check
SELECT count(*), min(stock) FROM products WHERE id IN (2, 3, 4);;
--check
SELECT count(*) FROM customers WHERE email >= 'test-' AND email < 'test.';;
