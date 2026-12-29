// PGlite: Postgres compiled to wasm, on an existing data directory (the counterpart of `postgres --single -D /pgdata`)
import { PGlite } from "@electric-sql/pglite";
const db = new PGlite(process.argv[2]);
const r = await db.query("select 'answer='||sum(x) as a from generate_series(1,1000) x");
console.log(r.rows[0].a);
if (process.argv[3] === "version") console.log((await db.query("select version()")).rows[0].version);
await db.close(); process.exit(0);
