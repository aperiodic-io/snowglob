// Plain Postgres, by CREATE DATABASE ... TEMPLATE. See python/src/snowglob_testkit/_template.py.
import { randomBytes, randomInt } from "node:crypto";
import { setTimeout as sleep } from "node:timers/promises";
import { TestkitError } from "./config.js";
import { need, SeedGone } from "./need.js";

const OWNER = 0x746b66, BUILD = 0x746b73;
const now = () => Math.floor(Date.now() / 1000);
const used = (comment) => Number(/ (\d+)$/.exec(comment)?.[1] ?? 0);

export class TemplateBackend {
  #db; #owner = 0; #opening; #url; #pg; #strategy;

  static async open(url) {
    const b = new TemplateBackend();
    b.#url = url;
    const pg = await need("pg", "Plain Postgres as a backend needs a driver: npm install --save-dev pg");
    b.#pg = pg.default ?? pg;
    await b.#sql("SELECT 1");
    const { host, port, user, password } = b.#db;
    if (host.startsWith("/")) {
      throw new TestkitError(`TESTKIT_PG_URL leads to the socket ${host}. Many clients cannot use that in a URL; give a host such as localhost.`);
    }
    Object.assign(b, { host, port, user, password: password ?? "", identity: `template ${user}` });
    const version = Number((await b.#sql("SHOW server_version_num"))[0].server_version_num);
    if (version < 130000) throw new TestkitError(`TESTKIT_PG_URL leads to Postgres ${Math.floor(version / 10000)}; 13 or later is needed.`);
    // Copying files needs two checkpoints, which are only cheap if nothing waits for the disk.
    const fast = version >= 150000 && (await b.#sql("SHOW fsync"))[0].fsync === "off";
    b.#strategy = fast ? " STRATEGY FILE_COPY" : "";
    return b;
  }

  async #connect() {
    if (this.#db) return;
    const db = new this.#pg.Client({ connectionString: this.#url, connectionTimeoutMillis: 10_000, application_name: "snowglob-testkit" });
    db.on("error", () => { if (this.#db === db) this.#db = undefined; }); // the next statement connects again
    try {
      await db.connect();
    } catch (e) {
      throw new TestkitError(`Cannot connect to the server that TESTKIT_PG_URL names: ${e.message || e.code}`);
    }
    for (;;) {
      // After a lost connection, take the old number again: our forks still carry it.
      this.#owner ||= randomInt(1, 2 ** 31);
      const r = await db.query("SELECT pg_try_advisory_lock($1, $2) AS ok", [OWNER, this.#owner]);
      if (r.rows[0].ok) break;
      this.#owner = 0;
    }
    this.#db = db;
  }

  async #sql(text, args) {
    await (this.#opening ??= this.#connect().finally(() => { this.#opening = undefined; }));
    const db = this.#db;
    try {
      return (await db.query(text, args)).rows;
    } catch (e) {
      if (/^[0-9A-Z]{5}$/.test(e.code ?? "") && !e.code.startsWith("57P")) throw e; // an answer from the server
      if (this.#db === db) this.#db = undefined;
      await (this.#opening ??= this.#connect().finally(() => { this.#opening = undefined; }));
      return (await this.#db.query(text, args)).rows;
    }
  }

  async has(seed) {
    const r = await this.#sql("SELECT coalesce(shobj_description(oid, 'pg_database'), '') AS c FROM pg_database WHERE datname = $1", [seed]);
    if (r.length && now() - used(r[0].c) > 600) await this.#touch(seed);
    return r.length > 0;
  }

  async #touch(seed) {
    await this.#sql(`COMMENT ON DATABASE ${seed} IS 'snowglob-testkit seed, used ${now()}'`).catch(() => {}); // somebody else does the same right now
  }

  async locked(seed, work) {
    const n = parseInt(seed.slice(-8), 16) - 2 ** 31;
    while (!(await this.#sql("SELECT pg_try_advisory_lock($1, $2) AS ok", [BUILD, n]))[0].ok) await sleep(100);
    try {
      return await work();
    } finally {
      await this.#sql("SELECT pg_advisory_unlock($1, $2)", [BUILD, n]);
    }
  }

  #address(name) {
    return { name, host: this.host, port: this.port, user: this.user, password: this.password, database: name };
  }

  #name(kind) {
    return `${kind}_${this.#owner.toString(16).padStart(8, "0")}_${randomBytes(4).toString("hex")}`;
  }

  async #create(name, template = "") {
    try {
      await this.#sql(`CREATE DATABASE ${name}${template}`);
    } catch (e) {
      if (e.code === "42501") {
        throw new TestkitError(`The user '${this.user}' of TESTKIT_PG_URL may not create databases. As a superuser: ALTER ROLE "${this.user}" CREATEDB;`);
      }
      if (e.code === "3D000") throw new SeedGone();
      throw new TestkitError(`CREATE DATABASE failed: ${e.message}`);
    }
  }

  async build(seed, fill) {
    const name = this.#name("tkb");
    await this.#create(name);
    try {
      await fill(this.#address(name));
      // Nobody may be connected to a database that is renamed or copied.
      await this.#sql(`ALTER DATABASE ${name} ALLOW_CONNECTIONS false`);
      for (const end = Date.now() + 10_000; ;) {
        await this.#sql("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = $1 AND backend_type = 'client backend'", [name]);
        try {
          await this.#sql(`ALTER DATABASE ${name} RENAME TO ${seed}`);
          break;
        } catch (e) {
          if (e.code === "42P04") return; // somebody else was faster
          if (e.code !== "55006" || Date.now() > end) throw new TestkitError(`The seeded database cannot be stored: ${e.message}`);
        }
      }
      await this.#touch(seed);
    } finally {
      await this.drop(name);
    }
  }

  async fork(seed, keep) {
    const name = this.#name(keep ? "tkk" : "tkf");
    await this.#create(name, ` TEMPLATE ${seed}${this.#strategy}`);
    return this.#address(name);
  }

  async drop(name) {
    await this.#sql(`DROP DATABASE IF EXISTS ${name} WITH (FORCE)`);
  }

  async #dropAll(names) {
    let n = 0;
    for (const name of names) await this.#sql(`DROP DATABASE ${name}`).then(() => n++, () => {});
    return n;
  }

  async reap() {
    // In this order: an owner takes its lock before it makes a fork.
    const names = (await this.#sql(
      "SELECT datname FROM pg_database d WHERE datname ~ '^tk[fb]_[0-9a-f]{8}_[0-9a-f]{8}$' AND pg_has_role(datdba, 'USAGE') " +
      "AND NOT EXISTS (SELECT FROM pg_stat_activity a WHERE a.datid = d.oid AND backend_type = 'client backend')")).map((r) => r.datname);
    if (!names.length) return 0;
    const live = new Set((await this.#sql(
      "SELECT objid::int8::text AS n FROM pg_locks WHERE locktype = 'advisory' AND objsubid = 2 AND classid = $1 AND granted", [OWNER])).map((r) => Number(r.n)));
    return this.#dropAll(names.filter((n) => !live.has(parseInt(n.split("_")[1], 16))));
  }

  async prune(project, keep) {
    const seeds = await this.#sql("SELECT datname, coalesce(shobj_description(oid, 'pg_database'), '') AS c FROM pg_database WHERE datname ~ $1", [`^tks_${project}_`]);
    const old = seeds.sort((a, b) => used(b.c) - used(a.c)).slice(keep).filter((s) => used(s.c) < now() - 3600);
    return this.#dropAll(old.map((s) => s.datname));
  }

  async close() {
    const db = this.#db;
    this.#db = undefined;
    await db?.end().catch(() => {});
  }
}
