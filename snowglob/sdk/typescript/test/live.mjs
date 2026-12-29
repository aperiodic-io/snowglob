// The client against a server. Nothing here depends on the runtime.
import { eq, ok, Skip, sleep, test, throws } from "./harness.mjs";

export function live(sdk, options) {
  const snowglob = new sdk.Snowglob(options);
  const machine = (name, fn) => test(name, () => snowglob.withMachine(fn));

  machine("state stays between commands", async (m) => {
    eq(m.created, true);
    await m.exec("mkdir -p a && cd a && export X='1 2'", { check: true });
    const r = await m.exec('pwd; echo "$X"; echo oops >&2; exit 3');
    eq([r.output, r.exitCode, r.success, r.timedOut, r.error, r.cwd], ["/work/a\n1 2\noops\n", 3, false, false, undefined, "/work/a"]);
    ok(r.execNs > 0 && r.summonNs >= 0);
    const e = await throws(sdk.CommandFailed, () => m.exec("echo why; exit 5", { check: true }));
    eq([e.result.exitCode, e.message], [5, "exit code 5: why"]);
    eq((await m.exec("echo $Y", { env: { Y: "ü" } })).output, "ü\n");
    eq((await m.exec("echo $Y")).output, "\n");
    const again = await snowglob.machine({ id: m.id });
    eq([again.created, (await again.exec("pwd")).output], [false, "/work/a\n"]);
    ok((await snowglob.machines()).some((s) => s.sessionId === m.id));
    eq((await snowglob.info(m.id)).sessionId, m.id);
  });

  machine("time limit of a command", async (m) => {
    const r = await m.exec("echo before; sleep 10", { timeoutMs: 500 });
    eq([r.timedOut, r.exitCode, r.output], [true, 124, "before\n"]);
  });

  machine("streaming", async (m) => {
    const s = m.stream("echo a; echo b >&2; exit 4");
    await throws(sdk.SnowglobError, () => s.result);
    const got = [];
    for await (const o of s) got.push([o.type, o.data]);
    eq(got.sort(), [["stderr", "b\n"], ["stdout", "a\n"]]);
    eq([s.result.exitCode, s.result.output], [4, ""]);
  });

  machine("a long time limit does not change exec", async (m) => {
    const r = await m.exec("echo a; echo ü; exit 4", { timeoutMs: 3_000_000 });
    eq([r.output, r.exitCode], ["a\nü\n", 4]);
    await throws(sdk.CommandFailed, () => m.exec("false", { timeoutMs: 3_000_000, check: true }));
  });

  machine("large output, streamed and not", async (m) => {
    const cmd = "head -c 3000000 /dev/zero | tr '\\0' x";
    eq((await m.exec(cmd)).output.length, 3_000_000);
    let n = 0;
    for await (const o of m.stream(cmd)) n += o.data.length;
    eq(n, 3_000_000);
  });

  machine("leaving a stream frees the machine", async (m) => {
    const t = performance.now();
    for await (const o of m.stream("echo x; sleep 20")) {
      eq(o.data, "x\n");
      break;
    }
    eq((await m.exec("echo free")).output, "free\n");
    ok(performance.now() - t < 6000, "the command was not stopped");
  });

  for (const [name, start] of [
    ["exec", (m, signal) => m.exec("sleep 20", { signal })],
    ["rpc", (m, signal) => m.rpc("import time; time.sleep(20)", { signal })],
    ["stream", (m, signal) => m.stream("sleep 20", { signal }).wait()],
  ]) {
    machine(`aborting ${name} frees the machine`, async (m) => {
      const t = performance.now();
      const c = new AbortController();
      setTimeout(() => c.abort(c), 300);
      await throws(c, () => start(m, c.signal));
      eq((await m.exec("echo free")).output, "free\n");
      ok(performance.now() - t < 6000, "the command was not stopped");
    });
  }

  machine("interrupt", async (m) => {
    eq(await m.interrupt(), false);
    const r = m.exec("sleep 20");
    while (!(await m.interrupt())) await sleep(20);
    ok((await r).exitCode !== 0);
  });

  machine("rpc", async (m) => {
    eq((await m.rpc("print(6 * 7)")).output, "42\n");
    await m.rpc("def handler(p): print(p[::-1])", { check: true });
    eq((await m.rpc({ payload: "äbc" })).output, "cbä\n");
    eq((await snowglob.run("import os; print(os.environ['A'])", { env: { A: "b" } })).output, "b\n");
    await throws(sdk.CommandFailed, () => snowglob.run("1/0", { check: true }));
  });

  machine("files", async (m) => {
    const blob = Uint8Array.from({ length: 128_000 }, (_, i) => i % 256);
    eq(await m.write("d/ü b&?.bin", blob), blob.length);
    const back = await m.read("d/ü b&?.bin");
    ok(back.length === blob.length && back.every((x, i) => x === blob[i]), "bytes differ");
    eq(await m.write("t", "\ufeffgrüße\r\n"), 12);
    eq(await m.readText("t"), "\ufeffgrüße\r\n");
    await m.write("empty", "");
    eq((await m.read("empty")).length, 0);
    await throws(sdk.NotFound, () => m.read("nothing"));
    await throws(sdk.TooLarge, () => m.write("big", new Uint8Array((1 << 20) + 1)));
  });

  machine("branch, checkout, undo", async (m) => {
    await m.write("f", "1");
    eq((await m.branch("one/ü")).name, "one/ü");
    await m.write("f", "2");
    eq((await m.undo()).reverted, true);
    eq(await m.readText("f"), "1");
    await m.exec("rm f");
    await m.checkout("one/ü");
    eq(await m.readText("f"), "1");
    ok((await m.status()).branches.includes("one/ü"));
    await throws(sdk.NotFound, () => m.checkout("two"));
  });

  machine("explore keeps one", async (m) => {
    await m.write("f", "0");
    const oops = new Error("oops");
    const x = await m.explore(["echo 1 > f", (m) => m.write("f", "22"), () => { throw oops; }]);
    eq(x.parallel, false);
    eq(x.outcomes.map((o) => o.status), ["fulfilled", "fulfilled", "rejected"]);
    eq([x.outcomes[0].value.exitCode, x.outcomes[1].value], [0, 2]);
    ok(x.outcomes[2].reason === oops);
    eq(await m.readText("f"), "0");
    await x.keep(1);
    eq(await m.readText("f"), "22");
    await throws(RangeError, () => x.keep(3));
    const nested = await m.explore([async (m) => {
      await m.write("f", "a");
      await (await m.explore(["echo b >> f", "echo c >> f"])).keep(1);
      return m.readText("f");
    }, "true"]);
    eq(nested.outcomes[0].value, "ac\n");
    await nested.keep(0);
    eq(await m.readText("f"), "ac\n");
  });

  machine("an aborted explore puts the machine back", async (m) => {
    await m.write("f", "0");
    const c = new AbortController();
    await throws(c, () => m.explore([() => m.write("f", "1").then(() => c.abort(c)), "echo 2 > f"], { signal: c.signal }));
    eq(await m.readText("f"), "0");
  });

  machine("fork", async (m) => {
    await m.write("f", "0");
    let forks;
    try {
      forks = await m.fork(3);
    } catch (e) {
      if (e instanceof sdk.Unsupported) throw new Skip("this server has no fork");
      throw e;
    }
    eq(forks.parallel, true);
    const ids = forks.machines.map((m) => m.id);
    const out = await forks.run(["echo 1 >> f; cat f", "exit 2", () => Promise.reject("no")]);
    eq([out[0].value.output, out[1].value.exitCode, out[2]], ["01\n", 2, { status: "rejected", reason: "no" }]);
    eq((await forks.run("echo x")).map((o) => o.value.output), ["x\n", "x\n", "x\n"]);
    const best = await forks.keep(0);
    eq([await best.readText("f"), await m.readText("f")], ["01\n", "0"]);
    const alive = (await snowglob.machines()).map((s) => s.sessionId);
    eq(ids.filter((i) => alive.includes(i)), [best.id]);
    await best.delete();
  });

  machine("fork under given ids, and attach", async (m) => {
    await m.write("f", "0");
    const ids = [`${m.id}.a`, `${m.id}.b`];
    const forks = await m.fork(ids);
    eq(forks.machines.map((m) => [m.id, m.template]), ids.map((i) => [i, m.template]));
    eq((await snowglob.machines({ prefix: `${m.id}.` })).map((s) => s.sessionId).sort(), ids);
    eq(await snowglob.attach(ids[0]).readText("f"), "0");
    await throws(sdk.Conflict, () => m.fork([`${m.id}.c`, ids[1]]));
    await forks.close();
    eq(await snowglob.machines({ prefix: `${m.id}.` }), []);
    await throws(sdk.NotFound, () => snowglob.attach(ids[0]).exec("true"));
    await throws(sdk.NotFound, () => snowglob.info(ids[0])); // attach has not created it
  });

  machine("checkpoints", async (m) => {
    const { features = [] } = await snowglob.health();
    if (!features.includes("checkpoints")) throw new Skip("this server has no ids for checkpoints");
    const a = await m.exec("echo 1 > f", { label: "first" });
    await m.write("f", "2");
    await m.rpc("open('/work/f', 'w').write('3')");
    const l = await m.checkpoints();
    eq(l.map((c) => [c.op, c.label]), [["exec", "first"], ["write", "/work/f"], ["rpc", "open('/work/f', 'w').write('3')"]]);
    eq([l[0].id, Math.abs(l[0].atUnixMs - Date.now()) < 60_000], [a.checkpoint, true]);
    const [f] = (await m.fork(1, { history: true, expiresAfterMs: 60_000 })).machines;
    eq((await snowglob.info(f.id)).expiresAfterS, 60);
    const u = await m.undo({ to: l[1].id });
    eq([u.reverted, u.to, u.checkpointsRemaining, await m.readText("f")], [true, l[1].id, 1, "1\n"]);
    await throws(sdk.NotFound, () => m.undo({ to: l[2].id }));
    eq([(await f.checkpoints()).length, await f.readText("f")], [3, "3"]);
    await f.delete();
    await m.branch("a/b");
    eq([await m.deleteBranch("a/b"), await m.deleteBranch("a/b"), (await m.status()).branches], [true, false, []]);
    await throws(sdk.NotFound, () => snowglob.attach("no-such-machine").deleteBranch("x"));
  });

  machine("copies that would repeat random numbers", async (m) => {
    const { features = [] } = await snowglob.health();
    if (!features.includes("fresh")) throw new Skip("this server does not know");
    const one = await m.fork(1, { fresh: "strict" });
    eq(one.machines[0].repeatsRandom, undefined);
    await one.close();
    await m.exec(`cp "$(python3 -c 'import sys; print(sys.executable)')" deno; ./deno -c 'import time; time.sleep(99)' > /dev/null 2>&1 &
                  while [ ! -e deno ]; do sleep 0.1; done; sleep 0.5`);
    await m.branch("b");
    await m.exec("true");
    for (const f of [() => m.fork(2, { fresh: "strict" }), () => m.undo({ fresh: "strict" }), () => m.checkout("b", { fresh: "strict" })])
      ok((await throws(sdk.Conflict, f)).message.includes("'deno'"));
    const forks = await m.fork();
    for (const l of [forks.machines[0].repeatsRandom, (await m.undo()).repeatsRandom, (await m.checkout("b")).repeatsRandom])
      eq(l.map((p) => p.program), ["deno"]);
    await forks.close();
  });

  test("what an old server lacks is refused before anything happens", async () => {
    const seen = [];
    const old = new sdk.Snowglob({ url: "http://old.invalid", fetch: async (url, init) => {
      seen.push(`${init.method} ${new URL(url).pathname}`);
      return new Response('{"ok":true,"status":"ok"}', { headers: { "Content-Type": "application/json" } });
    } });
    const m = old.attach("x");
    for (const f of [() => m.undo({ to: 5 }), () => m.checkpoints(), () => m.deleteBranch("b"), () => m.fork(1, { history: true }),
      () => m.fork(1, { fresh: "strict" }), () => m.undo({ fresh: "strict" }), () => m.checkout("b", { fresh: "strict" }),
      () => m.fork(1, { expiresAfterMs: 1 }), () => old.machine({ expiresAfterMs: 1 })]) await throws(sdk.Unsupported, f);
    eq([...new Set(seen)], ["GET /healthz"]);
  });

  machine("services", async (m) => {
    const port = 20_000 + Math.floor(Math.random() * 10_000); // machines of the fake server share one network
    await m.exec(`nohup python3 -m http.server ${port} >/dev/null 2>&1 &`, { check: true });
    const s = await m.waitForService(port);
    eq(s.port, port);
    ok(s.address.port > 0 && s.address.host !== "" && !s.address.host.includes(":"));
    try {
      await m.configureService(port, { sleepThroughTimers: true });
      eq((await m.services())[0].sleepThroughTimers, true);
    } catch (e) {
      if (!(e instanceof sdk.Unsupported)) throw e;
    }
    eq(await m.stopService(port), 1);
    await throws(sdk.RequestTimeout, () => m.waitForService(port, { timeoutMs: 100 }));
    eq(await m.stopService("all"), 0);
  });

  machine("park, templates, health, delete", async (m) => {
    eq(await m.park(), true);
    eq((await m.exec("echo up")).output, "up\n");
    eq((await snowglob.health()).status, "ok");
    const t = await snowglob.template("default");
    eq([t.status, t.builtIn], ["ready", true]);
    ok((await snowglob.templates()).some((t) => t.name === "default"));
    eq(await snowglob.deleteTemplate("no-such-template"), false);
    eq([await m.delete(), await m.delete(), await snowglob.delete(m.id)], [true, false, false]);
    await throws(sdk.NotFound, () => m.exec("true"));
  });

  test("many machines at once", async () => {
    const out = await Promise.all(Array.from({ length: 8 }, (_, i) =>
      snowglob.withMachine(async (m) => (await m.exec(`echo ${i}`)).output)));
    eq(out, Array.from({ length: 8 }, (_, i) => `${i}\n`));
  });

  test("a wrong key", async () => {
    await throws(sdk.AuthError, () => new sdk.Snowglob({ ...options, apiKey: "wrong" }).machines());
  });
}
