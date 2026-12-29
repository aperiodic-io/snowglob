// Settings, and the names of seeds. The same as python/src/snowglob_testkit/_config.py, whose comments explain it;
// python/tests/test_parity.py holds the two together.
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";

export class TestkitError extends Error {
  name = "TestkitError";
}

export const sha = (s) => createHash("sha256").update(s).digest("hex");
const SKIP = new Set([".git", "node_modules", "__pycache__", ".venv", ".pytest_cache", ".mypy_cache"]);
const DEFAULTS = {
  backend: "auto",
  seed: "",
  inputs: [],
  scope: "test", // for pytest; here because the file is shared
  url: "postgresql://{user}:{password}@{host}:{port}/{database}",
  env: ["DATABASE_URL"],
  project: "",
  keep_seeds: 5,
  image: "postgres:17-alpine",
};

function read(path) {
  try {
    return JSON.parse(readFileSync(path, "utf8"));
  } catch (e) {
    throw new TestkitError(`${path}: ${e.message}`);
  }
}

function find(start) {
  for (let dir = start; ; dir = dirname(dir)) {
    const own = join(dir, "snowglob-testkit.json");
    if (existsSync(own)) return [own, dir, read(own)];
    const pkg = join(dir, "package.json");
    if (existsSync(pkg)) {
      const section = read(pkg)["snowglob-testkit"];
      if (section !== undefined) return [pkg, dir, section];
    }
    if (dir === dirname(dir)) return [undefined, start, {}];
  }
}

/** Settings from snowglob-testkit.json, or "snowglob-testkit" in package.json, here or in a directory above. */
export function load({ cwd = process.cwd(), ...override } = {}) {
  const [source, root, raw] = find(resolve(cwd));
  const where = source ?? "snowglob-testkit";
  if (raw === null || typeof raw !== "object" || Array.isArray(raw)) throw new TestkitError(`${where}: expected an object with settings`);
  const given = { ...raw, ...Object.fromEntries(Object.entries(override).filter(([, v]) => v !== undefined)) };
  for (const [k, v] of Object.entries(given)) {
    if (!Object.hasOwn(DEFAULTS, k)) throw new TestkitError(`${where}: unknown setting '${k}'. There are: ${Object.keys(DEFAULTS).join(", ")}.`);
    if (k === "inputs" || k === "env") {
      given[k] = typeof v === "string" ? [v] : v;
      if (!Array.isArray(given[k]) || !given[k].every((x) => typeof x === "string")) throw new TestkitError(`${where}: '${k}' must be a list of strings`);
    } else if (typeof v !== typeof DEFAULTS[k]) {
      throw new TestkitError(`${where}: '${k}' must be a ${typeof DEFAULTS[k]}`);
    }
  }
  const c = { ...DEFAULTS, ...given, root, source, where };
  for (const [k, choices] of [["backend", ["auto", "snowglob", "template"]], ["scope", ["test", "worker"]]]) {
    if (!choices.includes(c[k])) throw new TestkitError(`${where}: '${k}' is '${c[k]}' but must be one of: ${choices.join(", ")}.`);
  }
  if (/[{}]/.test(c.url.replace(/\{(user|password|host|port|database)\}/g, ""))) {
    throw new TestkitError(`${where}: 'url' may only contain {user}, {password}, {host}, {port} and {database}; it is ${c.url}`);
  }
  return c;
}

export const projectId = (c) => sha(c.project || basename(c.root)).slice(0, 8);

export function seedName(c, identity) {
  const h = createHash("sha256").update(`snowglob-testkit 1\n${identity}\n${c.seed}\n`);
  for (const rel of files(c)) h.update(`${rel}\0${sha(readFileSync(join(c.root, rel)))}\n`);
  return `tks_${projectId(c)}_${h.digest("hex").slice(0, 16)}`;
}

function files(c) {
  if (c.seed && !c.inputs.length) {
    throw new TestkitError(`${c.where}: 'seed' is set but 'inputs' is not. List the files the seed depends on, for ` +
      `example ["migrations/**"]; without them a changed schema would go unnoticed.`);
  }
  const chosen = new Set();
  const found = c.inputs.length ? [...walk(c.root, "")] : [];
  for (const p of c.inputs) {
    const match = pattern(p);
    const hits = found.filter((f) => match.test(f));
    if (!hits.length) throw new TestkitError(`${c.where}: no file matches '${p}' of 'inputs' below ${c.root}.`);
    hits.forEach((f) => chosen.add(f));
  }
  return [...chosen].sort((a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b)));
}

function* walk(root, prefix) {
  for (const e of readdirSync(join(root, prefix), { withFileTypes: true })) {
    const rel = prefix + e.name;
    if (e.isDirectory()) {
      if (!SKIP.has(e.name)) yield* walk(root, `${rel}/`);
    } else if (!e.name.endsWith(".pyc") && (e.isFile() || (e.isSymbolicLink() && statSync(join(root, rel), { throwIfNoEntry: false })?.isFile()))) {
      yield rel;
    }
  }
}

function pattern(p) {
  p = p.replace(/^(\.\/)+|\/+$/g, "");
  if (p.startsWith("/") || p.startsWith("../")) throw new TestkitError(`'${p}' of 'inputs' lies outside the project. Put the settings file above it.`);
  if (p === "." || p === "") return /^/;
  const wild = { "**/": "(?:.*/)?", "**": ".*", "*": "[^/]*", "?": "[^/]" };
  const out = (p.match(/\*\*\/|\*\*|\*|\?|[^*?]+/g) ?? []).map((s) => wild[s] ?? s.replace(/[\\^$.*+?()[\]{}|/-]/g, "\\$&"));
  return new RegExp(`^${out.join("")}(?:/.*)?$`, "s");
}
