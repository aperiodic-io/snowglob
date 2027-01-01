// Retries, limits, cancellation and broken connections, against a server that follows a script.
import net from "node:net";
import { eq, ok, sleep, test, throws } from "./harness.mjs";

const enc = (s) => (typeof s === "string" ? Buffer.from(s) : s);

export function reply(status, body, headers = {}) {
  const data = enc(typeof body === "string" || body instanceof Uint8Array ? body : JSON.stringify(body));
  const h = Object.entries(headers).map(([k, v]) => `${k}: ${v}\r\n`).join("");
  return Buffer.concat([Buffer.from(`HTTP/1.1 ${status} X\r\n${h}Content-Length: ${data.length}\r\n\r\n`), data]);
}
const CHUNKED = "HTTP/1.1 200 X\r\nTransfer-Encoding: chunked\r\n\r\n";
const chunk = (d) => Buffer.concat([Buffer.from(`${enc(d).length.toString(16)}\r\n`), enc(d), Buffer.from("\r\n")]);
const chunks = (...c) => Buffer.concat([Buffer.from(CHUNKED), ...c.map(chunk), Buffer.from("0\r\n\r\n")]);
const created = reply(200, { ok: true, session_id: "m", cwd: "/work", template: "default", created: true });
const done = (output) => reply(200, { ok: true, cwd: "/", result: { exit_code: 0, output } });
const busy = reply(429, { ok: false, error: "slow down" }, { "Retry-After": "0" });
const oops = reply(503, { ok: false, error: "later" });
const hangUp = null;

/**
 * Each step answers one request: bytes, `hangUp`, a number of milliseconds to stay silent, or a list of
 * these. After the last step every request gets `{"ok":true}`. Interrupts are counted apart.
 */
async function scripted(steps, options, scenario) {
  const s = { requests: [], interrupts: 0, conns: 0 };
  const open = new Set();
  const server = net.createServer((c) => {
    const conn = ++s.conns;
    open.add(c);
    c.on("error", () => {});
    c.on("close", () => open.delete(c));
    let buf = Buffer.alloc(0);
    let work = Promise.resolve();
    c.on("data", (d) => {
      buf = Buffer.concat([buf, d]);
      for (;;) {
        const end = buf.indexOf("\r\n\r\n");
        if (end < 0) return;
        const [line, ...rest] = buf.subarray(0, end).toString().split("\r\n");
        const headers = Object.fromEntries(rest.map((l) => [l.split(":")[0].toLowerCase(), l.slice(l.indexOf(":") + 1).trim()]));
        const size = Number(headers["content-length"] ?? 0);
        if (buf.length < end + 4 + size) return;
        const body = buf.subarray(end + 4, end + 4 + size).toString();
        buf = buf.subarray(end + 4 + size);
        const [method, path] = line.split(" ");
        let step;
        if (path.endsWith("/interrupt")) {
          s.interrupts++;
          step = reply(200, { ok: true, interrupted: true });
        } else {
          s.requests.push({ method, path, headers, body, conn });
          step = steps.length ? steps.shift() : reply(200, { ok: true, status: "ok" });
        }
        work = work.then(async () => {
          for (const part of Array.isArray(step) ? step : [step]) {
            if (part === hangUp) c.destroy();
            else if (typeof part === "number") await sleep(part);
            else if (!c.destroyed) c.write(part);
          }
        });
      }
    });
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  steps = [...steps];
  try {
    await scenario({ url: `http://127.0.0.1:${server.address().port}`, apiKey: "key", ...options }, s);
  } finally {
    for (const c of open) c.destroy();
    server.close();
  }
}

export function transport(sdk) {
  const script = (name, steps, options, scenario) =>
    test(name, () => scripted(steps, options, (o, s) => scenario(new sdk.Snowglob(o), s)));

  script("429 is retried for any request", [created, busy, busy, done("hi")], {}, async (c, s) => {
    const m = await c.machine({ id: "m" });
    eq((await m.exec("x")).output, "hi");
    eq(s.requests.length, 4);
  });

  script("Retry-After is honoured", [reply(429, { error: "x", retry_after_s: 0.4 })], {}, async (c) => {
    const t = performance.now();
    await c.health();
    ok(performance.now() - t >= 390);
  });

  script("Retry-After beyond the deadline fails at once", [reply(429, { error: "x" }, { "Retry-After": "30" })], { timeoutMs: 5000 }, async (c) => {
    const t = performance.now();
    const e = await throws(sdk.RateLimited, () => c.health());
    ok(performance.now() - t < 1000);
    eq([e.status, e.reason, e.retryAfterMs, e.name], [429, "x", 30_000, "RateLimited"]);
  });

  script("503 Retry-After is exposed", [
    reply(503, { ok: false, error: "later", retry_after_s: 2 }),
    reply(503, { ok: false, error: "later" }, { "Retry-After": "3" }),
  ], { maxRetries: 0 }, async (c, s) => {
    for (const after of [2000, 3000]) {
      const e = await throws(sdk.ServerError, () => c.health());
      eq([e.status, e.reason, e.retryAfterMs], [503, "later", after]);
    }
    eq(s.requests.length, 2);
  });

  script("retries are limited", Array(9).fill(busy), { maxRetries: 2 }, async (c, s) => {
    await throws(sdk.RateLimited, () => c.health());
    eq(s.requests.length, 3);
  });

  script("421 is retried for any request", [created, reply(421, { error: "other" }), done("hi")], {}, async (c, s) => {
    eq((await (await c.machine({ id: "m" })).exec("x")).output, "hi");
    eq(s.requests.map((r) => r.body.length > 2), [true, true, true]);
  });

  script("redirects are not followed", [reply(302, "", { Location: "http://127.0.0.1:9/" })], {}, async (c) => {
    eq((await throws(sdk.APIError, () => c.health())).reason, "unexpected redirect");
  });

  script("only harmless requests are repeated after 5xx", [oops, created, oops, reply(200, { parked: true }), ...Array(7).fill(oops)], {}, async (c, s) => {
    const m = await c.machine({ id: "m" }); // the client chose the id, so this may be repeated
    eq(await m.park(), true);
    const before = s.requests.length;
    for (const call of [() => m.exec("x"), () => m.rpc("x"), () => m.write("f", ""), () => m.undo(), () => m.branch("b"),
      () => m.checkout("b"), () => m.fork()]) await throws(sdk.ServerError, call);
    eq(s.requests.length - before, 7);
  });

  script("a cut body is a lost reply", [created, [reply(200, "x".repeat(100)).subarray(0, 80), hangUp], reply(200, "whole"),
    [reply(200, "x".repeat(100)).subarray(0, 80), hangUp]], {}, async (c) => {
    const m = await c.machine({ id: "m" });
    eq(await m.readText("f"), "whole");
    ok((await throws(sdk.TransportError, () => m.exec("x"))).sent);
  });

  test("a refused connection is retried", async () => {
    const s = net.createServer();
    await new Promise((r) => s.listen(0, "127.0.0.1", r));
    const { port } = s.address();
    await new Promise((r) => s.close(r));
    let calls = 0;
    const c = new sdk.Snowglob({ url: `http://127.0.0.1:${port}`, maxRetries: 1, fetch: (...a) => (calls++, fetch(...a)) });
    eq((await throws(sdk.TransportError, () => c.run("1"))).sent, false);
    eq(calls, 2);
  });

  const kinds = { 400: "BadRequest", 401: "AuthError", 403: "AuthError", 404: "NotFound", 405: "Unsupported", 409: "Conflict", 413: "TooLarge", 418: "APIError" };
  script("client errors are not repeated", Object.keys(kinds).map((k) => reply(k, { ok: false, error: "no" })), {}, async (c, s) => {
    let n = 0;
    for (const [status, name] of Object.entries(kinds)) {
      const e = await throws(sdk[name], () => c.health());
      eq([e.status, e.reason, e.name, s.requests.length], [Number(status), "no", name, ++n]);
    }
  });

  script("errors that are not JSON", [reply(502, "<h1>Bad gateway</h1>"), reply(200, "hello")], { maxRetries: 0 }, async (c) => {
    eq((await throws(sdk.ServerError, () => c.health())).reason, "<h1>Bad gateway</h1>");
    await throws(sdk.SnowglobError, () => c.health());
  });

  script("a connection is reused", [], {}, async (c, s) => {
    for (let i = 0; i < 10; i++) await c.health();
    ok(s.conns <= 2, `${s.conns} connections`); // Node may open one before the first is free again
  });

  script("no answer", [5000], { timeoutMs: 200 }, async (c, s) => {
    const t = performance.now();
    await throws(sdk.RequestTimeout, () => c.health());
    ok(performance.now() - t < 1500);
    eq(s.requests.length, 1);
  });

  const no = (error) => reply(400, { ok: false, error });
  const refusals = ["unknown field 'label'", "Unknown field `label`", "unknown field 'auth.password'", "unknown field 'other'", "'label' must be a string"];
  script("options the server does not know", refusals.map(no), {}, async (c) => {
    const m = c.attach("m");
    const e = await throws(sdk.Unsupported, () => m.exec("x", { label: "a" }));
    eq([e.status, e.reason], [400, 'this server does not support "label"']);
    await throws(sdk.Unsupported, () => m.stream("x", { label: "a" }).wait());
    await throws(sdk.Unsupported, () => c.buildTemplate({ name: "t", image: "i", auth: { username: "u", password: "p" } }));
    await throws(sdk.BadRequest, () => m.exec("x", { label: "a" }));
    await throws(sdk.BadRequest, () => m.exec("x", { label: "a" }));
  });

  script("a cut output says so", [created, reply(200, { ok: true, cwd: "/", result: { exit_code: 0, output: "a", truncated: true } }), done("b")], {}, async (c) => {
    const m = await c.machine({ id: "m" });
    eq([(await m.exec("x")).truncated, (await m.exec("y")).truncated], [true, false]);
  });

  script("giving up on a command stops it", [created, 5000], { timeoutMs: 200 }, async (c, s) => {
    const m = await c.machine({ id: "m" });
    await throws(sdk.RequestTimeout, () => m.exec("x", { timeoutMs: 100 }));
    eq(s.interrupts, 1);
  });

  script("the command limit extends the request", [created, [500, done("")]], { timeoutMs: 250 }, async (c, s) => {
    const m = await c.machine({ id: "m" });
    ok((await m.exec("x", { timeoutMs: 2000 })).success);
    eq(JSON.parse(s.requests[1].body), { command: "x", timeout_ms: 2000 });
  });

  const text = "grüße 🐢\n";
  const events = [{ type: "stdout", data: text }, { type: "stderr", data: "no\0" }, { type: "exit", ok: true, cwd: "/tmp", result: { exit_code: 3 } }]
    .map((e) => Buffer.from(JSON.stringify(e) + "\n"));
  const whole = Buffer.concat(events);
  for (const size of [1, 7, 1e6]) {
    const parts = [];
    for (let i = 0; i < whole.length; i += size) parts.push(whole.subarray(i, i + size));
    script(`stream events split into ${size}`, [created, chunks(...parts)], {}, async (c) => {
      const s = (await c.machine({ id: "m" })).stream("x");
      const got = [];
      for await (const o of s) got.push(o);
      eq(got, [{ type: "stdout", data: text }, { type: "stderr", data: "no\0" }]);
      eq([s.result.exitCode, s.result.cwd], [3, "/tmp"]);
    });
  }

  script("leaving a stream early stops the command", [created, [CHUNKED, chunk(events[0]), 5000]], {}, async (c, s) => {
    for await (const _ of (await c.machine({ id: "m" })).stream("x")) break;
    eq(s.interrupts, 1);
  });

  script("a finished or unused stream does not interrupt", [created, chunks(events[2])], {}, async (c, s) => {
    const m = await c.machine({ id: "m" });
    await m.stream("x").wait();
    await m.stream("x").return();
    eq([s.interrupts, s.requests.length], [0, 2]);
  });

  script("a stream without exit", [created, chunks(events[0]), [CHUNKED, chunk(events[0]), 50, hangUp]], {}, async (c, s) => {
    const m = await c.machine({ id: "m" });
    await throws(sdk.TransportError, () => m.stream("x").wait());
    await throws(sdk.TransportError, () => m.stream("x").wait());
    eq(s.interrupts, 0);
  });

  script("refused streams", [created, reply(404, { error: "no" }), chunks('{"type":"exit","ok":false,"error":"gone"}\n')], {}, async (c, s) => {
    const m = await c.machine({ id: "m" });
    await throws(sdk.NotFound, () => m.stream("x").wait());
    eq((await throws(sdk.SnowglobError, () => m.stream("x").wait())).message, "gone");
    eq(s.interrupts, 0);
  });

  const beats = Array(6).fill([chunk("\n"), 100]).flat();
  script("silence is bounded, length is not", [created, [CHUNKED, ...beats, chunk(events[2]), "0\r\n\r\n"], [CHUNKED, 5000]], { timeoutMs: 300 }, async (c, s) => {
    const m = await c.machine({ id: "m" });
    await m.stream("x").wait();
    await throws(sdk.RequestTimeout, () => m.stream("x").wait());
    eq(s.interrupts, 1);
  });

  script("a slow reader is not a silent server", [created, [CHUNKED, chunk(events[0]), 100, chunk(events[2]), "0\r\n\r\n"]], { timeoutMs: 300 }, async (c) => {
    const s = (await c.machine({ id: "m" })).stream("x");
    for await (const _ of s) await sleep(600);
    eq(s.result.exitCode, 3);
  });

  for (const [name, start, step] of [
    ["exec", (m, signal) => m.exec("x", { signal }), 5000],
    ["stream", (m, signal) => m.stream("x", { signal }).wait(), [CHUNKED, 5000]],
  ]) {
    script(`aborting ${name}`, [created, step], {}, async (c, s) => {
      const m = await c.machine({ id: "m" });
      const stop = new AbortController();
      const p = throws(stop, () => start(m, stop.signal));
      while (s.requests.length < 2) await sleep(5);
      stop.abort(stop);
      await p;
      eq(s.interrupts, 1);
      await throws(stop, () => start(m, stop.signal)); // aborted beforehand: nothing is sent
      eq([s.requests.length, s.interrupts], [2, 1]);
    });
  }

  script("aborting spares the machine's other commands", [created, 5000, [500, done("mine")]], {}, async (c, s) => {
    const m = await c.machine({ id: "m" });
    const stop = new AbortController();
    const a = throws(stop, () => m.exec("a", { signal: stop.signal }));
    while (s.requests.length < 2) await sleep(5);
    const b = m.exec("b");
    await sleep(50);
    stop.abort(stop);
    await a;
    eq([(await b).output, s.interrupts], ["mine", 0]);
  });

  script("aborting while waiting to retry", [reply(429, { error: "x" }, { "Retry-After": "20" })], {}, async (c, s) => {
    const t = performance.now();
    const e = await throws(DOMException, () => c.health({ signal: AbortSignal.timeout(200) }));
    eq([e.name, s.requests.length], ["TimeoutError", 1]);
    ok(performance.now() - t < 1500);
  });

  script("unnamed machines are deleted, named ones stay", [created, reply(200, {}), created], {}, async (c, s) => {
    await (await c.machine())[Symbol.asyncDispose]();
    await (await c.machine({ id: "mine" }))[Symbol.asyncDispose]();
    eq(s.requests.map((r) => r.method), ["POST", "DELETE", "POST"]);
    ok(/^m-[0-9a-f]{16}$/.test(JSON.parse(s.requests[0].body).session_id));
  });

  const three = [1, 2, 3].map((i) => ({ session_id: `x-${i}`, template: "default", created: true }));
  script("several forks are one request", [created, reply(200, { ok: true, sessions: three }), reply(200, {}), reply(200, {}), reply(200, {})], {}, async (c, s) => {
    const m = await c.machine({ id: "m" });
    const forks = await m.fork(3, { branch: "b" });
    eq(forks.machines.map((m) => m.id), ["x-1", "x-2", "x-3"]);
    const { session_id, ...sent } = JSON.parse(s.requests[1].body);
    eq(sent, { count: 3, branch: "b" });
    eq(/^m-[0-9a-f]{16}$/.test(session_id), true);
    await forks.close();
    eq(s.requests.length, 5);
  });

  const rules = { allow: [{ preset: "pypi" }] };
  script("the network is asked for", [reply(200, { ok: true, features: ["strict_fields"] }), created, reply(200, { session_id: "f" })], {}, async (c, s) => {
    const m = await c.machine({ id: "m", network: rules });
    await m.fork(1, { network: rules });
    eq(s.requests.slice(1).map((r) => JSON.parse(r.body).network), [rules, rules]);
  });
  script("or refused, not left out", [reply(200, { ok: true })], {}, async (c, s) => {
    await throws(sdk.Unsupported, () => c.machine({ id: "m", network: rules }));
    eq(s.requests.length, 1);
  });

  script("a half done fork leaves nothing behind", [created, reply(200, { session_id: "f1" }), busy], { maxRetries: 0 }, async (c, s) => {
    const m = await c.machine({ id: "m" });
    await throws(sdk.RateLimited, () => m.fork(["f1", "f2", "f3"]));
    eq(s.requests.slice(1).map((r) => `${r.method} ${r.path.slice(-3)}`), ["POST ork", "POST ork", "DELETE /f1"]);
  });

  script("the key and paths are sent correctly", [created, reply(200, "")], {}, async (c, s) => {
    await (await c.machine({ id: "a/b c" })).read("ü & ?.txt");
    eq(s.requests[0].headers.authorization, "Bearer key");
    eq(s.requests[1].path, "/v1/sessions/m/files?path=%C3%BC%20%26%20%3F.txt");
  });

  script("bad arguments", [created], {}, async (c, s) => {
    for (const url of ["ftp://x", "http://", "http://u:p@h", "http://h?x=1"]) await throws(TypeError, () => new sdk.Snowglob({ url }));
    for (const apiKey of ["a b", "a\r\nX: y", "é"]) await throws(TypeError, () => new sdk.Snowglob({ url: "http://h", apiKey }));
    const m = await c.machine({ id: "m" });
    for (const f of [() => c.machine({ id: ".." }), () => c.info("")]) await throws(TypeError, f);
    for (const f of [() => m.exec("x", { timeoutMs: 0 }), () => m.rpc("x", { timeoutMs: NaN })]) await throws(RangeError, f);
    eq(s.requests.length, 1);
  });
}
