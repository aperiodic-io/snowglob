// A project in a directory of its own, and ways to run things in it. The counterpart of python/tests/conftest.py.
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import pg from "pg";
import { Snowglob } from "../../../sdk/typescript/dist/esm/index.js";

const js = join(import.meta.dirname, "..");
const python = process.env.PYTHON ?? "python3";

/** A throwaway Postgres and the fake snowglob on it; with TESTKIT_REAL_SNOWGLOB=1, the snowglob that SNOWGLOB_URL names. */
export async function servers() {
  const p = spawn(python, [join(js, "../devserver/servers.py")], { stdio: ["ignore", "pipe", "inherit"] });
  let text = "";
  for await (const d of p.stdout) {
    text += d;
    if (/SNOWGLOB_API_KEY=.*\n/.test(text)) break;
  }
  const env = Object.fromEntries(text.trim().split("\n").map((l) => l.split(/=(.*)/s).slice(0, 2)));
  const { TESTKIT_PG_URL, ...snowglob } = env;
  if (process.env.TESTKIT_REAL_SNOWGLOB) Object.assign(snowglob, { SNOWGLOB_URL: process.env.SNOWGLOB_URL, SNOWGLOB_API_KEY: process.env.SNOWGLOB_API_KEY });
  const client = new Snowglob({ url: snowglob.SNOWGLOB_URL, apiKey: snowglob.SNOWGLOB_API_KEY });
  return {
    template: { env: { TESTKIT_PG_URL }, names: async () => (await query(TESTKIT_PG_URL, "select datname from pg_database")).map((r) => r.datname) },
    snowglob: { env: snowglob, names: async () => (await client.machines()).map((m) => m.sessionId) },
    stop: () => new Promise((done) => { p.on("exit", done); p.kill(); }),
  };
}

export async function query(url, sql) {
  const db = new pg.Client(url);
  await db.connect();
  try {
    return (await db.query(sql)).rows;
  } finally {
    await db.end();
  }
}

export class Project {
  constructor(server, files) {
    mkdirSync(join(js, ".tmp"), { recursive: true });
    this.dir = mkdtempSync(join(js, ".tmp/p-"));
    this.server = server;
    this.name = this.dir.split("/").at(-1);
    this.env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^(SNOWGLOB_|TESTKIT_|PG[A-Z]|DATABASE_URL|NODE_|VITEST|JEST|CI$)/.test(k)));
    Object.assign(this.env, server.env, { NO_COLOR: "1", DATABASE_URL: "postgresql://production/db" });
    mkdirSync(join(this.dir, "node_modules"));
    symlinkSync(js, join(this.dir, "node_modules/snowglob-testkit"));
    symlinkSync(join(js, "../../sdk/typescript"), join(this.dir, "node_modules/snowglob-sdk"));
    this.write("package.json", JSON.stringify({ type: "module" }));
    this.write("schema.sql", "create table t as select g id from generate_series(1, 100) g;");
    this.settings();
    this.write("q.js", `import pg from "pg";
export async function q(url, sql) {
  const db = new pg.Client(url); await db.connect();
  try { return (await db.query(sql)).rows[0]; } finally { await db.end(); }
}
export const url = process.env.DATABASE_URL;`);
    for (const [name, text] of Object.entries(files)) this.write(name, text);
  }

  settings(s = {}) {
    const base = { seed: "echo seeded >> seeds.log && psql -Xqv ON_ERROR_STOP=1 -f schema.sql", inputs: ["schema.sql"], project: this.name };
    this.write("snowglob-testkit.json", JSON.stringify({ ...base, ...s }));
  }

  write(name, text) {
    mkdirSync(dirname(join(this.dir, name)), { recursive: true });
    writeFileSync(join(this.dir, name), text);
  }

  has(name) {
    return existsSync(join(this.dir, name));
  }

  get seeds() {
    return this.has("seeds.log") ? readFileSync(join(this.dir, "seeds.log"), "utf8").split("seeded").length - 1 : 0;
  }

  /** Forks that exist, of any project. */
  async forks() {
    return (await this.server.names()).filter((n) => /^tk[fbk]_/.test(n));
  }

  start(...cmd) {
    const p = spawn(cmd[0], cmd.slice(1), { cwd: this.dir, env: this.env, stdio: ["ignore", "pipe", "pipe"], detached: true });
    p.text = "";
    p.stdout.on("data", (d) => (p.text += d));
    p.stderr.on("data", (d) => (p.text += d));
    p.done = new Promise((done) => p.on("close", (code) => done(code)));
    return p;
  }

  async run(...cmd) {
    const p = this.start(...cmd);
    const timer = setTimeout(() => { p.text += "\nHANGS"; process.kill(-p.pid, "SIGKILL"); }, 90_000);
    const status = await p.done;
    clearTimeout(timer);
    return { status, out: p.text };
  }

  vitest(...args) {
    return this.run(join(js, "node_modules/.bin/vitest"), "run", ...args);
  }

  jest(...args) {
    return this.run("node", "--experimental-vm-modules", "--no-warnings", join(js, "node_modules/jest/bin/jest.js"), ...args);
  }

  remove() {
    rmSync(this.dir, { recursive: true, force: true });
  }
}

export async function eventually(what, ms = 30_000) {
  for (const end = Date.now() + ms; ;) {
    const r = await what();
    if (r) return r;
    if (Date.now() > end) throw new Error("waited in vain");
    await sleep(30);
  }
}
