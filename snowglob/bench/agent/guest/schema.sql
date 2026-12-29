create table customers(id int primary key, name text not null);
create table orders(id int primary key, customer int not null references customers, cents int not null, status text not null, at timestamptz not null);
insert into customers select i, 'customer ' || i from generate_series(1, 200) i;
insert into orders select i, 1 + i * 7919 % 200, 100 + i * 104729::bigint % 150000,
  (array['new','paid','shipped','cancelled'])[1 + i * 31 % 4], timestamptz '2026-01-01' + i * interval '53 minutes' from generate_series(1, 10000) i;
create index on orders(customer);
vacuum analyze;
