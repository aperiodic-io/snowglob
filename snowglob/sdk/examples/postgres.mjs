// The same as postgres.py for Node: `npm install pg`, and `npm run build` in ../typescript.
import pg from "pg";
import { Snowglob } from "../typescript/dist/esm/index.js";

/** Open the database machine with this id, or make it. */
async function postgres(snowglob, id) {
  await snowglob.buildTemplate({ name: "postgres-17", image: "postgres:17-alpine", sizeMib: 1024 }); // returns at once if it exists
  // Anyone who can reach the port may log in. By default the server exposes it on loopback only.
  const m = await snowglob.machine({ id, template: "postgres-17", env: { POSTGRES_HOST_AUTH_METHOD: "trust" } });
  if (m.created) {
    await m.exec("docker-entrypoint.sh postgres > /var/log/postgres.log 2>&1 &", { check: true });
    // The port alone isn't enough: Postgres opens it a moment before it lets anybody in.
    await m.exec("until pg_isready -q -h 127.0.0.1; do sleep 0.05; done", { timeoutMs: 120_000, check: true });
  }
  return m;
}

/** What a serverless function would do for each request. */
async function query(m, sql, values) {
  const { address } = await m.waitForService(5432);
  const db = new pg.Client({ ...address, user: "postgres" });
  await db.connect();
  try {
    return (await db.query(sql, values)).rows;
  } finally {
    await db.end();
  }
}

const snowglob = new Snowglob();
const m = await postgres(snowglob, "example-postgres-node");
await query(m, "create table if not exists visits (at timestamptz default now(), who text)");
await query(m, "insert into visits (who) values ($1)", ["node"]);
const [{ n }] = await query(m, "select count(*)::int as n from visits");
console.log(m.created ? "created," : "found,", n, "visits");

await m.branch("before migration");
await query(m, "truncate visits");
await m.checkout("before migration");
const [after] = await query(m, "select count(*)::int as n from visits");
if (after.n !== n) throw new Error(`${after.n} visits instead of ${n}`);
console.log("the truncate is gone,", n, "visits are back");

console.log("asleep:", await m.park());
const t = performance.now();
await query(m, "select 1");
console.log(`woke up and answered in ${(performance.now() - t).toFixed(1)} ms`);
