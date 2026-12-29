import { spawn } from "node:child_process";
import { load, projectId, seedName, TestkitError } from "./config.js";
import { SeedGone } from "./need.js";

export { load, TestkitError };

const HELP = `There is no database server to fork from. Set one of these:
  TESTKIT_PG_URL=postgresql://postgres@localhost/postgres    any Postgres from 13 on; the user must be allowed to create databases
  SNOWGLOB_URL=http://127.0.0.1:8787 SNOWGLOB_API_KEY=mote_...       a snowglob server`;

/** Until a fork is made, code must not reach the database that the shell happens to name. */
export const NOWHERE = "postgresql://nobody:x@127.0.0.1:1/no-fork-was-made-yet";

async function connect(c) {
  const { TESTKIT_PG_URL: pg, SNOWGLOB_URL: snowglob } = process.env;
  let kind = process.env.TESTKIT_BACKEND || c.backend;
  if (!["auto", "snowglob", "template"].includes(kind)) throw new TestkitError(`TESTKIT_BACKEND is '${kind}' but must be one of: auto, snowglob, template.`);
  if (kind === "auto") kind = snowglob ? "snowglob" : pg ? "template" : "";
  if (kind === "template" && pg) return (await import("./template.js")).TemplateBackend.open(pg);
  if (kind === "snowglob" && snowglob) return (await import("./snowglob.js")).SnowglobBackend.open(c.image);
  if (kind) throw new TestkitError(`The backend is to be '${kind}' but ${kind === "template" ? "TESTKIT_PG_URL" : "SNOWGLOB_URL"} is not set.\n${HELP}`);
  throw new TestkitError(HELP);
}

export class Testkit {
  #seed;

  static async open(options) {
    const kit = new Testkit();
    kit.config = load(options);
    kit.backend = await connect(kit.config);
    return kit;
  }

  /** Name of the seed for the present schema, built now if there is none yet. */
  seed() {
    return (this.#seed ??= this.#ensure()); // a failure is remembered too, so that it is not repeated for each test
  }

  async #ensure() {
    const { backend: b, config: c } = this;
    const name = seedName(c, b.identity);
    if (!(await b.has(name))) {
      await b.locked(name, async () => {
        if (await b.has(name)) return;
        await b.build(name, (f) => this.#fill(f));
        await b.prune(projectId(c), c.keep_seeds);
      });
    }
    return name;
  }

  /** A new database. With `keep` it outlives this process until `with-fork --clean`. */
  async fork({ keep = false } = {}) {
    for (let i = 0; i < 3; i++) {
      try {
        return this.#fork(await this.backend.fork(await this.seed(), keep));
      } catch (e) {
        if (!(e instanceof SeedGone)) throw e;
        this.#seed = undefined; // pruned or cleaned by somebody else
      }
    }
    throw new TestkitError("The seed disappears as soon as it has been built. Is something deleting it?");
  }

  #fork(f) {
    const format = (template) => {
      const parts = { ...f, host: f.host.includes(":") ? `[${f.host}]` : f.host };
      for (const k of ["user", "password", "database"]) parts[k] = encodeURIComponent(f[k]);
      return template.replace(/\{(user|password|host|port|database)\}/g, (_, k) => String(parts[k]));
    };
    const url = format(this.config.url);
    const env = { PGHOST: f.host, PGPORT: String(f.port), PGUSER: f.user, PGPASSWORD: f.password, PGDATABASE: f.database };
    for (const name of this.config.env) env[name] = url;
    const drop = () => this.backend.drop(f.name);
    return { ...f, url, env, format, drop, [Symbol.asyncDispose ?? Symbol.for("Symbol.asyncDispose")]: drop };
  }

  async #fill(f) {
    const { seed, root } = this.config;
    if (!seed) return;
    const p = spawn(seed, { shell: true, cwd: root, env: { ...process.env, ...this.#fork(f).env }, stdio: ["ignore", "pipe", "pipe"] });
    const out = [];
    p.stdout.on("data", (d) => out.push(d));
    p.stderr.on("data", (d) => out.push(d));
    const how = await new Promise((done, fail) => {
      p.on("error", fail);
      p.on("close", (code, signal) => done(code === 0 ? "" : signal ? `signal ${signal}` : `exit code ${code}`));
    });
    if (!how) return;
    const tail = Buffer.concat(out).toString().trim().split("\n").slice(-40).map((l) => `  | ${l}`);
    throw new TestkitError([`The seed command failed with ${how}: ${seed}`, `  directory: ${root}`, ...tail].join("\n"));
  }

  /** Delete the forks of processes that are gone. */
  reap() {
    return this.backend.reap();
  }

  close() {
    return this.backend.close();
  }
}

/**
 * A fork for each test, for any runner with these hooks: `const db = useFork()` inside a file or `describe`, then
 * `db.url` inside a test. The variables name it too, so tests of one file must not run at the same time.
 */
export function useFork({ beforeAll = globalThis.beforeAll, beforeEach = globalThis.beforeEach, afterEach = globalThis.afterEach,
  afterAll = globalThis.afterAll, ...options } = {}) {
  let kit, fork, restore;
  beforeAll(async () => { kit = await Testkit.open(options); });
  beforeEach(async () => {
    fork = await kit.fork();
    restore = setenv(fork.env);
  });
  afterEach(async () => {
    restore?.();
    const f = fork;
    fork = restore = undefined;
    await f?.drop();
  });
  afterAll(() => kit?.close());
  return new Proxy({}, {
    get(_, k) {
      if (typeof k !== "string") return undefined;
      if (!fork) throw new TestkitError("useFork(): there is a database only while a test runs. Read `url` inside the test, not beside it.");
      return fork[k];
    },
  });
}

/** Set variables; returns a function that puts the old values back. */
export function setenv(env, target = process.env) {
  const old = Object.keys(env).map((k) => [k, target[k]]);
  Object.assign(target, env);
  return () => old.forEach(([k, v]) => { if (v === undefined) delete target[k]; else target[k] = v; });
}
