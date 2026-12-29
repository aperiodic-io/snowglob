// Checks the types and runs the tests in every runtime found, against $SNOWGLOB_URL or the fake server.
import { execFile, spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

process.chdir(fileURLToPath(new URL("..", import.meta.url)));
const env = { ...process.env, NO_COLOR: "1" };
let fake;
if (!env.SNOWGLOB_URL) {
  fake = spawn("python3", ["../conformance/fake_server.py", "--port", "0"], { stdio: ["ignore", "pipe", "inherit"] });
  const text = await new Promise((yes, no) => {
    let s = "";
    fake.stdout.on("data", (d) => /API key: \S+\n/.test((s += d)) && yes(s));
    fake.on("exit", () => no(new Error("the fake server did not start")));
  });
  [, env.SNOWGLOB_URL] = /listening on (\S+)/.exec(text);
  [, env.SNOWGLOB_API_KEY] = /API key: (\S+)/.exec(text);
}
const tsc = existsSync("node_modules/.bin/tsc") ? "node_modules/.bin/tsc" : "tsc";
const jobs = {
  types: [tsc, "-p", "test"],
  node: [process.execPath, "test/main.mjs"],
  bun: ["bun", "test/main.mjs"],
  deno: [env.DENO ?? "deno", "run", "--no-lock", "--allow-net", "--allow-env", "--allow-read", "test/main.mjs"],
  chromium: [process.execPath, "test/browser.mjs"],
};
let failed = false;
await Promise.all(Object.entries(jobs).map(([name, [cmd, ...args]]) => new Promise((done) =>
  execFile(cmd, args, { env, timeout: 120_000 }, (e, out, err) => {
    const missing = e?.code === "ENOENT" || /Cannot find module 'playwright'/.test(err);
    failed ||= !!e && !missing;
    console.log(`${missing ? "MISSING" : e ? "FAILED " : "ok     "} ${name}  ${missing ? "" : (out + (e ? err : "")).trim()}`);
    done();
  }))));
fake?.kill();
process.exit(failed ? 1 : 0);
