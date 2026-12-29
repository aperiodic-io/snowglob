-- An example. Replace it with your own.
CREATE TABLE items (id int PRIMARY KEY, name text NOT NULL, price numeric(10, 2) NOT NULL);
INSERT INTO items SELECT i, 'item ' || i, i / 4.0 FROM generate_series(1, 1000) i;
VACUUM (ANALYZE) items;
