// Uses the published vers-burst JavaScript client, unmodified.   official.mjs CLIENT_DIR URL KEY
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { pathToFileURL } from "node:url";

const [path, url, key] = process.argv.slice(2);
const { Burst, assertExecOk } = await import(pathToFileURL(`${path}/dist/esm/index.js`).href);
const status = (n) => (e) => e.statusCode === n;

const b = new Burst({ apiKey: key, baseUrl: url });
assert.equal((await b.healthz()).ok, true);
const name = `ct-js-${randomUUID().slice(0, 12)}`;
const sh = await b.session({ sessionId: name, env: { WHO: "wörld" } });
assert.deepEqual([sh.sessionId, sh.cwd], [name, "/work"]);
let r = assertExecOk(await sh.exec("echo hello $WHO"));
assert.equal(r.output, "hello wörld\n");
assert.equal((await sh.exec("exit 3")).exit_code, 3);
await sh.exec("cd /tmp; export K=v1");
assert.equal(sh.cwd, "/tmp");
assert.equal((await sh.exec("echo $K$X", 5000, { X: "x" })).output, "v1x\n");
r = await sh.exec("sleep 9", 300);
assert.equal(r.ok, false);
assert.match(r.error, /timed out/);

let out = "", err = "";
r = await sh.execStream("echo a; echo b >&2; exit 4", { onStdout: (s) => (out += s), onStderr: (s) => (err += s) });
assert.deepEqual([out, err, r.ok, r.exit_code], ["a\n", "b\n", true, 4]);

await sh.writeFile("d/x y.bin", new Uint8Array([0, 255, 1]));
assert.deepEqual([...(await sh.readFile("d/x y.bin"))], [0, 255, 1]);
await assert.rejects(sh.readFile("missing"), status(404));

await sh.exec("echo 1 > /work/f");
assert.equal((await sh.branch("side")).name, "side");
await sh.exec("echo 2 > /work/f");
await sh.checkout("side");
assert.equal((await sh.exec("cat /work/f")).output, "1\n");
await sh.exec("rm /work/f");
assert.equal((await sh.undo()).reverted, true);
assert.equal((await sh.exec("cat /work/f")).output, "1\n");

assert.equal((await sh.rpc({ code: "def handler(p): return p[::-1]" })).exit_code, 0);
assert.equal((await sh.rpc({ payload: "abc" })).output, "cba\n");

assert.equal(await sh.interrupt(), false);
const t = Date.now(), slow = sh.exec("sleep 20");
await new Promise((f) => setTimeout(f, 500));
assert.equal(await sh.interrupt(), true);
assert.notEqual((await slow).exit_code, 0);
assert.ok(Date.now() - t < 5000);

assert.deepEqual(await sh.services(), []);
assert.equal((await sh.stopService("all")).stopped, 0);
assert.equal((await sh.park()).parked, true);
assert.deepEqual((await sh.status()).branches, ["side"]);
assert.ok((await b.listSessions()).some((s) => s.session_id === name));
assert.match(await sh.handleToolCall("shell_exec", { command: "echo hi" }), /hi/);
await sh.close();
assert.ok(!(await b.listSessions()).some((s) => s.session_id === name));
assert.equal((await b.getTemplate("default")).status, "ready");
await assert.rejects(new Burst({ apiKey: "wrong", baseUrl: url }).session(), status(401));
console.log("ok");
