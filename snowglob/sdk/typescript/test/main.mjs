// Runs in Node, Bun and Deno: main.mjs [name filter], with $SNOWGLOB_URL and $SNOWGLOB_API_KEY set.
import { createRequire } from "node:module";
import process from "node:process";
import * as esm from "../dist/esm/index.js";
import { eq, ok, run, test } from "./harness.mjs";
import { live } from "./live.mjs";
import { transport } from "./transport.mjs";

test("the CommonJS build works", async () => {
  const cjs = createRequire(import.meta.url)("../dist/cjs/index.js");
  eq(Object.keys(cjs).sort(), Object.keys(esm).sort());
  ok((await new cjs.Snowglob().health()).status === "ok");
});
live(esm, {});
transport(esm);
const r = await run((m) => console.log(m), process.argv[2]);
console.log(`${r.passed} passed, ${r.failed} failed, ${r.skipped} skipped`);
process.exit(r.failed ? 1 : 0);
