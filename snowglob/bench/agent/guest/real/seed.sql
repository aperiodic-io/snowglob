insert into shop_customer(id, name) select i, 'customer ' || i from generate_series(1, 500) i;
insert into shop_order(customer_id, cents, status) select 1 + i * 7919 % 500, 100 + i * 104729::bigint % 150000,
  (array['new','paid','shipped','cancelled'])[1 + i * 31 % 4] from generate_series(1, 50000) i;
