// A snowglob server. See python/src/snowglob_testkit/_snowglob.py, which uses the same names, settings and password.
import { execFileSync } from "node:child_process";
import { createHmac, randomBytes } from "node:crypto";
import { existsSync, readFileSync, readlinkSync } from "node:fs";
import { hostname } from "node:os";
import { sha, TestkitError } from "./config.js";
import { need, SeedGone } from "./need.js";

const SETTINGS = "fsync=off synchronous_commit=off full_page_writes=off";
const DAY = 86400;

export class SnowglobBackend {
  static async open(image) {
    const b = new SnowglobBackend();
    b.sdk = await need("snowglob-sdk", "snowglob as a backend needs its client: npm install --save-dev snowglob/sdk/typescript");
    b.image = image;
    const what = `snowglob ${image}\n${SETTINGS}`;
    b.password = createHmac("sha256", process.env.SNOWGLOB_API_KEY ?? "").update(what).digest("hex").slice(0, 24);
    b.identity = `${what}\n${sha(b.password)}`;
    b.base = `tks_base_${sha(b.identity).slice(0, 16)}`;
    b.snowglob = new b.sdk.Snowglob();
    await b.#explained(() => b.snowglob.machines());
    return b;
  }

  async #explained(work) {
    const { APIError, AuthError, SnowglobError, TransportError, Unsupported } = this.sdk;
    const url = process.env.SNOWGLOB_URL;
    try {
      return await work();
    } catch (e) {
      if (e instanceof Unsupported) {
        throw new TestkitError(`The snowglob server at ${url} cannot fork machines. Use a newer one, or plain Postgres with TESTKIT_PG_URL and "backend": "template".`);
      }
      if (e instanceof AuthError) throw new TestkitError(`The snowglob server at ${url} refuses SNOWGLOB_API_KEY: ${e.message}`);
      if (e instanceof TransportError) throw new TestkitError(`Cannot reach the snowglob server at SNOWGLOB_URL=${url}: ${e.message}`);
      if (e instanceof APIError || e instanceof SnowglobError) throw new TestkitError(`The snowglob server at ${url} reports: ${e.message}`);
      throw e;
    }
  }

  #id(kind) {
    return `${kind}_${host()}_${process.pid}_${started(process.pid)}_${randomBytes(4).toString("hex")}`;
  }

  async #fork(parent, name) {
    // `Machine.fork` neither lets us choose the name nor returns the addresses; see API_NEEDS.md.
    let r;
    try {
      r = await this.snowglob.http.json({ method: "POST", path: `/v1/sessions/${parent}/fork`, json: { session_id: name } });
    } catch (e) {
      if (e instanceof this.sdk.NotFound) throw new SeedGone();
      throw e;
    }
    const s = r.services?.find((x) => x.port === 5432);
    if (s && !["", "0.0.0.0", "::"].includes(s.bind_addr)) return this.#address(name, { host: s.bind_addr, port: s.tap_port });
    return this.#address(name, (await (await this.snowglob.machine({ id: name })).waitForService(5432)).address);
  }

  #address(name, { host, port }) {
    return { name, host, port, user: "app", password: this.password, database: "app" };
  }

  has(seed) {
    return this.#explained(async () => {
      try {
        const { idleSecs } = await this.snowglob.info(seed);
        // Forking does not count as use, and `prune` goes by that.
        if (idleSecs > 3600) await (await this.snowglob.machine({ id: seed })).exec(":");
        return true;
      } catch (e) {
        if (e instanceof this.sdk.NotFound) return false;
        throw e;
      }
    });
  }

  /** Node cannot lock files. Two processes may do the same work; the first to publish wins. */
  locked(_seed, work) {
    return work();
  }

  async #publish(builder, seed) {
    try {
      await this.#fork(builder, seed);
    } catch (e) {
      if (!(e instanceof this.sdk.Conflict)) throw e;
    }
  }

  async #boot() {
    const id = this.#id("tkb");
    const template = `tk_${this.image.replace(/[^A-Za-z0-9_.-]/g, "_").slice(-60)}`;
    await this.snowglob.buildTemplate({ name: template, image: this.image });
    const env = { POSTGRES_USER: "app", POSTGRES_PASSWORD: this.password, POSTGRES_DB: "app" };
    const m = await this.snowglob.machine({ id, template, env });
    try {
      const flags = SETTINGS.split(" ").map((s) => `-c ${s}`).join(" ");
      await m.exec(`docker-entrypoint.sh postgres ${flags} > /var/log/postgres.log 2>&1 &`, { check: true });
      try {
        await m.waitForService(5432, { timeoutMs: 180_000 });
        await m.exec("until pg_isready -qh 127.0.0.1; do sleep 0.1; done; psql -qU app -c 'SELECT 1'", { check: true, timeoutMs: 60_000 });
      } catch (e) {
        const log = await m.exec("tail -20 /var/log/postgres.log");
        throw new TestkitError(`${this.image} does not start on snowglob: ${e.message}\n${log.output}`);
      }
      await this.#publish(id, this.base);
    } finally {
      await m.delete();
    }
  }

  build(seed, fill) {
    return this.#explained(async () => {
      if (!(await this.has(this.base))) await this.#boot();
      const name = this.#id("tkb");
      const f = await this.#fork(this.base, name);
      try {
        await fill(f);
        await this.#publish(name, seed);
      } finally {
        await this.drop(name);
      }
    });
  }

  fork(seed, keep) {
    return this.#explained(() => this.#fork(seed, this.#id(keep ? "tkk" : "tkf")));
  }

  drop(name) {
    return this.#explained(() => this.snowglob.delete(name));
  }

  async #dropAll(names) {
    return (await Promise.all(names.map((n) => this.snowglob.delete(n)))).filter(Boolean).length;
  }

  reap() {
    return this.#explained(async () => {
      const dead = (await this.snowglob.machines()).filter((s) => {
        const m = /^tk[fb]_([0-9a-f]{8})_(\d+)_(\w+)_[0-9a-f]{8}$/.exec(s.sessionId);
        return m && (m[1] === host() ? started(Number(m[2])) !== m[3] : Math.min(s.idleSecs, s.ageS) > DAY);
      });
      return this.#dropAll(dead.map((s) => s.sessionId));
    });
  }

  prune(project, keep) {
    return this.#explained(async () => {
      const seeds = (await this.snowglob.machines()).filter((s) => s.sessionId.startsWith(`tks_${project}_`));
      const old = seeds.sort((a, b) => a.idleSecs - b.idleSecs).slice(keep).filter((s) => s.idleSecs > 3600);
      return this.#dropAll(old.map((s) => s.sessionId));
    });
  }

  async close() {}
}

let here;
function host() {
  if (here) return here;
  let where;
  try {
    where = readFileSync("/proc/sys/kernel/random/boot_id", "utf8").trim() + readlinkSync("/proc/self/ns/pid");
  } catch {
    where = hostname();
  }
  return (here = sha(where).slice(0, 8));
}

let mine;
function started(pid) {
  if (pid === process.pid && mine) return mine;
  let out = "0";
  try {
    // The name in parentheses may contain anything.
    const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
    const t = stat.slice(stat.lastIndexOf(")") + 1).trim().split(/\s+/);
    if (!"ZX".includes(t[0])) out = t[19];
  } catch {
    if (!existsSync("/proc/self/stat")) {
      try {
        const text = execFileSync("ps", ["-o", "lstart=", "-p", String(pid)], { encoding: "utf8", env: { ...process.env, LC_ALL: "C" } });
        if (text.trim()) out = sha(text.trim().split(/\s+/).join(" ")).slice(0, 8);
      } catch {
        // No such process.
      }
    }
  }
  if (pid === process.pid) mine = out;
  return out;
}
