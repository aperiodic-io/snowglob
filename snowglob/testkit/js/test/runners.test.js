import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";
import { eventually, Project, servers } from "./project.js";

let all;
before(async () => { all = await servers(); });
after(() => all.stop());

const VITEST = {
  "vitest.config.js": `export default { test: { globalSetup: "snowglob-testkit/setup", setupFiles: "snowglob-testkit/vitest-file", maxWorkers: 3 } }`,
};
const JEST = {
  "jest.config.js": `export default { globalSetup: "snowglob-testkit/setup", globalTeardown: "snowglob-testkit/teardown",
    testEnvironment: "snowglob-testkit/jest", transform: {}, maxWorkers: 3, testMatch: ["**/*.test.{js,cjs}"] }`,
};
// Each file finds the variable set while its imports are evaluated, and changes what the others would see.
const PER_FILE = (head) => `${head}
import { q, url } from "./q.js";
test("own database", async () => {
  expect(url).toBe(process.env.DATABASE_URL);
  expect((await q(url, "select count(*)::int n from t")).n).toBe(100);
  await q(url, "delete from t");
});
test("the same one", async () => { expect((await q(url, "select count(*)::int n from t")).n).toBe(0); });
`;

for (const kind of ["template", "snowglob"]) {
  describe(kind, () => {
    const project = (files) => new Project(all[kind], files);
    const clean = async (p) => {
      assert.deepEqual(await p.forks(), []);
      p.remove();
    };

    test("vitest: a database for each file", async () => {
      const p = project({ ...VITEST, ...Object.fromEntries([1, 2, 3, 4, 5].map((i) => [`f${i}.test.js`, PER_FILE(`import { test, expect } from "vitest";`)])) });
      for (const pool of ["forks", "threads"]) {
        const { status, out } = await p.vitest(`--pool=${pool}`);
        assert.equal(status, 0, out);
        assert.match(out, /10 passed/);
      }
      assert.equal(p.seeds, 1);
      p.write("schema.sql", "create table t as select 1 id");
      const { status, out } = await p.vitest();
      assert.equal(status, 1, "the changed schema is noticed");
      assert.match(out, /expected 1 to be 100/);
      await clean(p);
    });

    test("vitest: a database for each test, also for concurrent ones", async () => {
      const p = project({
        "vitest.config.js": `export default { test: { globalSetup: "snowglob-testkit/setup" } }`,
        "a.test.js": `import { expect } from "vitest"; import { test } from "snowglob-testkit/vitest"; import { q } from "./q.js";
test.concurrent.for([1, 2, 3, 4, 5, 6])("%i", async (_, { db, expect }) => {
  expect((await q(db.url, "delete from t returning (select count(*)::int from t) n")).n).toBe(100);
});
test("none", () => { expect(process.env.DATABASE_URL).toMatch(/no-fork-was-made-yet/); });`,
      });
      const { status, out } = await p.vitest();
      assert.equal(status, 0, out);
      assert.match(out, /7 passed/);
      await clean(p);
    });

    test("jest: a database for each file, and for each test", async () => {
      const p = project({
        ...JEST, "f1.test.js": PER_FILE(""), "f2.test.js": PER_FILE(""), "f3.test.js": PER_FILE(""),
        "each.test.cjs": `/** @jest-environment-options {"scope": "test"} */
const atImport = process.env.DATABASE_URL, seen = new Set();
let before;
beforeEach(() => { before = process.env.DATABASE_URL; });
test.each([1, 2, 3])("%i", async () => {
  const { q } = await import("./q.js"), url = process.env.DATABASE_URL;
  expect(before).toBe(url);
  expect(atImport).toMatch(/no-fork-was-made-yet/);
  expect(seen.has(url)).toBe(false);
  seen.add(url);
  expect((await q(url, "delete from t returning (select count(*)::int from t) n")).n).toBe(100);
});
test.skip("skipped", () => {});
test.todo("todo");`,
      });
      const { status, out } = await p.jest();
      assert.equal(status, 0, out);
      assert.match(out, /9 passed/);
      assert.doesNotMatch(out, /did not exit|open handles|force exited/);
      assert.equal(p.seeds, 1);
      await clean(p);
    });

    test("useFork, with node:test", async () => {
      const p = project({ "a.test.js": `import { after, afterEach, before, beforeEach, test } from "node:test"; import assert from "node:assert";
import { useFork } from "snowglob-testkit"; import { q } from "./q.js";
const db = useFork({ beforeAll: before, beforeEach, afterEach, afterAll: after });
assert.throws(() => db.url, /inside the test/);
for (const i of [1, 2]) test(String(i), async () => {
  assert.equal(process.env.DATABASE_URL, db.url);
  assert.equal((await q(db.url, "delete from t returning (select count(*)::int from t) n")).n, 100);
});` });
      const { status, out } = await p.run("node", "--test");
      assert.equal(status, 0, out);
      await clean(p);
    });

    test("a failing seed is explained once, before any test", async () => {
      const p = project({ ...VITEST, ...JEST, "a.test.js": "", "b.test.js": "", "schema.sql": "select nope" });
      for (const run of ["vitest", "jest"]) {
        const { status, out } = await p[run]();
        assert.equal(status, 1, out);
        assert.equal(out.match(/column "nope" does not exist/g)?.length, 1, out);
        assert.match(out, /The seed command failed with exit code 3/);
      }
      assert.equal(p.seeds, 2);
      await clean(p);
    });

    test("crashed workers, interrupted and killed runs", async () => {
      const slow = (n) => `import { test } from "vitest"; import { writeFileSync } from "node:fs";
test("x", async () => { writeFileSync("ready.${n}", ""); await new Promise((r) => setTimeout(r, 60_000)); }, 90_000);`;
      const p = project({
        ...VITEST, "crash.test.js": `import { test } from "vitest"; test("x", () => { process.kill(process.pid, "SIGKILL"); });`,
        "slow1.test.js": slow(1), "slow2.test.js": slow(2), "quick.test.js": PER_FILE(`import { test, expect } from "vitest";`),
      });
      const crash = await p.vitest("crash");
      assert.equal(crash.status, 1, crash.out);
      assert.deepEqual(await p.forks(), [], "tidied up at the end of the same run");

      const { bin } = { bin: `${import.meta.dirname}/../node_modules/.bin/vitest` };
      const dead = p.start(bin, "run", "slow");
      await eventually(() => p.has("ready.1") && p.has("ready.2"));
      process.kill(-dead.pid, "SIGKILL");
      await dead.done;
      assert.equal((await p.forks()).length, 2);
      await eventually(async () => {
        const quick = await p.vitest("quick");
        assert.equal(quick.status, 0, quick.out);
        return (await p.forks()).length === 0;
      });

      p.write("slow1.test.js", slow(3));
      const stopped = p.start(bin, "run", "slow1");
      await eventually(() => p.has("ready.3"));
      process.kill(-stopped.pid, "SIGINT");
      await stopped.done;
      // Vitest may end before its workers have; what they left goes with the next run.
      await eventually(async () => (await p.vitest("quick")) && (await p.forks()).length === 0);
      p.remove();
    });
  });
}

test("no server", async () => {
  const p = new Project({ env: {}, names: async () => [] }, { ...VITEST, "a.test.js": "" });
  const { status, out } = await p.vitest();
  assert.equal(status, 1);
  assert.match(out, /There is no database server to fork from/);
  p.remove();
});
