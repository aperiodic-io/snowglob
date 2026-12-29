-- A typical release: columns, a backfill, an index, constraints, a new table and a trigger. The backfill touches 5,000 orders whatever the seed.
ALTER TABLE customers ADD COLUMN tier text NOT NULL DEFAULT 'basic';;
UPDATE customers SET tier = 'gold' WHERE id <= 4000 AND balance > 900;;
ALTER TABLE customers ADD CONSTRAINT tier_known CHECK (tier IN ('basic', 'gold', 'v:i:'));;
ALTER TABLE orders ADD COLUMN total numeric(14,2);;
UPDATE orders o SET total = s.t FROM (SELECT order_id, sum(qty * price) t FROM order_items WHERE order_id <= 5000 GROUP BY 1) s WHERE s.order_id = o.id;;
CREATE INDEX orders_total ON orders(status, total) WHERE total IS NOT NULL;;
CREATE UNIQUE INDEX products_title ON products(title);;
ALTER TABLE orders ADD CONSTRAINT total_positive CHECK (total >= 0) NOT VALID;;
CREATE TABLE refunds(id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, order_id bigint NOT NULL REFERENCES orders, amount numeric(12,2) NOT NULL);;
CREATE FUNCTION refund_check() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.amount > (SELECT total FROM orders WHERE id = NEW.order_id) THEN RAISE EXCEPTION 'too much'; END IF; RETURN NEW; END $$;;
CREATE TRIGGER refund_check BEFORE INSERT ON refunds FOR EACH ROW EXECUTE FUNCTION refund_check();;
INSERT INTO refunds(order_id, amount) SELECT id, total / 2 FROM orders WHERE id <= 100;;
--check
SELECT count(*), sum(amount) FROM refunds;;
--check
SELECT tier, count(*) FROM customers WHERE id <= 4000 GROUP BY 1 ORDER BY 1;;
--check
SELECT status, sum(total) FROM orders WHERE total IS NOT NULL GROUP BY 1 ORDER BY 1;;
