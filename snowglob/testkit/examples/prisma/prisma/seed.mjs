import pg from "pg";

const db = new pg.Client(process.env.DATABASE_URL);
await db.connect();
await db.query(`INSERT INTO "Product" (name, stock) SELECT 'product ' || g, g FROM generate_series(1, 1000) g`);
await db.end();
