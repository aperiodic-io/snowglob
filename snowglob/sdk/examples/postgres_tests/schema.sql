create table products (id int primary key, name text not null, stock int not null check (stock >= 0));
create table orders (id int generated always as identity primary key, product int not null references products, n int not null);
insert into products select i, 'product ' || i, 10 from generate_series(1, 20000) i;
analyze;
