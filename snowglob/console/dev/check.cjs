// Browser check against the mock server:  NODE_PATH=$(npm root -g) node dev/check.cjs [screenshot-dir]
const { chromium } = require("playwright");
const { spawn } = require("node:child_process");
const path = require("node:path"), fs = require("node:fs");
const out = process.argv[2] || null;
const problems = [];
const ok = (c, what) => { console.log(c ? "ok  " : "FAIL", what); if (!c) problems.push(what); };
const boot = (port, fail = "") => new Promise((res) => { const p = spawn(process.execPath, [path.join(__dirname, "mock.mjs"), String(port)], { env: { ...process.env, MOCK_FAIL: fail } }); p.stdout.once("data", () => res(p)); });

// Text contrast on what is actually painted, plus horizontal overflow.
const audit = () => {
  const lum = (c) => { const f = c.map((v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * f[0] + 0.7152 * f[1] + 0.0722 * f[2]; };
  const rgb = (s) => (s.match(/[\d.]+/g) || []).map(Number), low = [];
  for (const e of document.querySelectorAll("body *")) {
    if (![...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim()) || !e.getClientRects().length || e.closest(".sr-only,.skip,:disabled,noscript,option")) continue;
    let b = e, bg; while (b && (bg = rgb(getComputedStyle(b).backgroundColor), bg.length === 4 && bg[3] === 0)) b = b.parentElement;
    if (!b) continue;
    const a = lum(rgb(getComputedStyle(e).color).slice(0, 3)), c = lum(bg.slice(0, 3)), k = (Math.max(a, c) + 0.05) / (Math.min(a, c) + 0.05);
    if (k < 4.5) low.push(`${e.tagName}.${e.className} "${e.textContent.trim().slice(0, 30)}" ${k.toFixed(2)}`);
  }
  const wide = [...document.querySelectorAll("body *")].filter((e) => e.getBoundingClientRect().right > innerWidth + 1 && !e.closest("pre,.tree-scroll,.table-scroll,.skip,.sr-only,textarea,thead")).slice(0, 5).map((e) => e.tagName + "." + e.className);
  return { low, over: document.documentElement.scrollWidth > innerWidth, wide, noname: [...document.querySelectorAll("button,input,textarea,a")].filter((e) => e.getClientRects().length && !(e.textContent.trim() || e.getAttribute("aria-label") || e.labels?.length)).map((e) => e.outerHTML.slice(0, 80)) };
};

(async () => {
  const browser = await chromium.launch(), port = 8791, url = `http://127.0.0.1:${port}/`;
  let srv = await boot(port);
  const open = async (page, opts = {}) => {
    const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 }, colorScheme: "light", ...opts }), p = await ctx.newPage();
    p.on("console", (m) => { if (m.type() === "error" && !/status of (404|401|403|429|500)|ERR_CONNECTION|ERR_INTERNET/.test(m.text())) problems.push(`console: ${m.text()}`); });
    p.on("pageerror", (e) => problems.push(`pageerror: ${e.message}`));
    p.on("dialog", () => problems.push("dialog opened: markup was executed"));
    p.on("request", (r) => { if (!r.url().startsWith(url)) problems.push(`external request ${r.url()}`); });
    await p.goto(url + page); await p.waitForTimeout(700);
    return p;
  };
  // the fold and the interactive parts
  const p = await open("index.html");
  ok(/µs|ns/.test(await p.textContent("#r-boot")), "first machine boots on load");
  ok(await p.isVisible("#strip-mock"), "mock data is labelled");
  let n = 0; p.on("request", (r) => { if (r.url().endsWith("/rpc")) n++; });
  await p.click("#code"); await p.keyboard.type("x=1", { delay: 80 }); await p.waitForTimeout(300);
  ok(n === 3, `three keystrokes, ${n} machines`);
  n = 0; const b = await p.locator("#boot").boundingBox();
  await p.mouse.move(b.x + 20, b.y + 20); await p.mouse.down(); await p.waitForTimeout(1200); await p.mouse.up(); await p.waitForTimeout(150); const held = n; await p.waitForTimeout(400);
  ok(held >= 5 && n === held, `hold boots a stream (${held}) and stops`);
  n = 0; await p.focus("#boot"); await p.keyboard.press("Enter"); await p.waitForTimeout(200); ok(n === 1, "Enter on the button boots one");
  await p.click("text=Leave a trace"); await p.waitForTimeout(300); await p.click("#boot"); await p.waitForTimeout(300);
  ok(/visits so far: 2/.test(await p.textContent("#output")), "keep mode keeps state");
  // tree
  const step = async (sel) => { await p.click(sel); await p.waitForFunction(() => !document.querySelector("#tree-root").classList.contains("working")); };
  const file = () => p.textContent("#tree-root .tree-file");
  for (const t of ["Add a line", "Add a line", "Delete everything"]) await step(`#tree-root >> text=${t}`);
  ok(/no such file/.test(await file()), "delete everything empties the machine");
  await step("#tree-root .tree-undo"); ok(/line 2/.test(await file()), "undo brings it back");
  await p.focus('#tree-root .node[data-id="n1"]'); await p.keyboard.press("Enter"); await p.waitForTimeout(400);
  ok((await file()) === "line 1\n", "checkout by keyboard");
  await step("#tree-root >> text=Add a line"); await p.fill("#tree-root .tree-name", "retry"); await step("#tree-root >> text=Branch");
  await step("#tree-root >> text=Reverse the file");
  ok((await p.locator("#tree-root .node").count()) === 6 && /line 3\nline 1/.test(await file()), "history forks");
  // postgres, burst, compare
  await p.locator("#postgres-panel").scrollIntoViewIfNeeded(); await p.waitForSelector("#pg-form:not([hidden])"); await p.waitForTimeout(200);
  ok(/Asleep/.test(await p.textContent("#pg-body")), "postgres starts asleep");
  await p.click("#pg-form button"); await p.waitForSelector("#pg-result pre"); await p.waitForFunction(() => document.querySelector("#postgres-panel").dataset.state === "awake"); ok(true, "a query wakes it");
  await p.click("#grid-go"); await p.waitForFunction(() => /1,000 machines booted/.test(document.querySelector("#grid-text").textContent)); await p.waitForTimeout(400);
  ok(await p.isDisabled("#grid-go"), "burst cools down");
  ok(/not measured/.test(await p.textContent("#compare-root")), "gaps read 'not measured'");
  const shot = async (page, name) => out && (fs.mkdirSync(out, { recursive: true }), await page.screenshot({ path: path.join(out, `${name}.png`), fullPage: true }));
  await p.mouse.move(0, 0); await shot(p, "home-desktop-light");
  // audits
  for (const scheme of ["light", "dark"]) for (const [w, tag] of [[1280, "desktop"], [360, "mobile"]]) for (const pg of ["index", "docs", "console"]) {
    const q = await open(`${pg}.html`, { viewport: { width: w, height: 800 }, colorScheme: scheme, reducedMotion: "reduce", hasTouch: w < 500 });
    if (pg === "index") { for (let i = 0; i < 2; i++) { await q.click("#tree-root >> text=Add a line"); await q.waitForTimeout(300); } await q.locator("#postgres").scrollIntoViewIfNeeded(); await q.waitForTimeout(500); }
    if (pg === "console") { await q.fill("#key-label", "ci"); await q.click("#key-form button"); await q.waitForSelector(".secret"); await q.click('[aria-label="Open the tree of agent-42"]'); await q.waitForTimeout(400); }
    const a = await q.evaluate(audit);
    ok(!a.low.length && !a.over && !a.wide.length && !a.noname.length, `${pg} ${tag} ${scheme} ${JSON.stringify(a.low.length || a.over || a.wide.length || a.noname.length ? a : "")}`);
    if (!(pg === "index" && tag === "desktop" && scheme === "light")) await shot(q, `${pg}-${tag}-${scheme}`);
    await q.context().close();
  }
  // console flows
  const c = await open("console.html");
  await c.fill("#tpl-name", "bad"); await c.fill("#tpl-image", "bad:latest"); await c.click("#tpl-form button"); await c.waitForSelector(".tag-building"); await c.waitForSelector(".tag-failed", { timeout: 9000 }); ok(true, "template build is followed to its end");
  await c.click('[aria-label="Revoke laptop"]'); ok(/Really/.test(await c.textContent('[aria-label="Revoke laptop"]')), "revoke asks twice"); await c.click('[aria-label="Revoke laptop"]'); await c.waitForSelector('[aria-label="Revoke laptop"]', { state: "detached" });
  await c.click("#logout"); await c.waitForSelector("#signin:not([hidden])"); await c.fill("#token", "nope"); await c.click("#token-form button"); await c.waitForSelector("#login-note .notice"); await c.fill("#token", "mock"); await c.click("#token-form button"); await c.waitForSelector("#account:not([hidden])"); ok(true, "sign out, wrong token, sign in");
  const d = await open("docs"); await d.waitForURL("**/docs.html"); ok(true, "/docs resolves");
  // faults
  srv.kill(); await p.click("#boot"); await p.waitForTimeout(500); ok(await p.isVisible("#strip-offline"), "server gone: strip shown");
  for (const [f, sel, re] of [["429", "#run-note", /runs in/], ["500", "#run-note", /<img/], ["empty", "#pg-body", /No Postgres/], ["nodemo", "#output", /mock server/], ["signedout", "#pg-body", /Sign in/]]) {
    srv = await boot(port, f); const q = await open("index.html"); await q.locator(sel).scrollIntoViewIfNeeded(); await q.waitForTimeout(700);
    ok(re.test(await q.textContent(sel)), `fault ${f}`);
    if (f === "signedout") { await q.click("#tree-root >> text=Add a line"); await q.waitForTimeout(300); ok(/Sign in/.test(await q.textContent("#tree-root .tree-note")), "tree asks to sign in"); await q.click("#grid-go"); await q.waitForTimeout(200); ok(/Sign in/.test(await q.textContent("#grid-note")), "burst asks to sign in"); }
    if (f === "empty") await shot(q, "home-empty");
    await q.context().close(); srv.kill(); await new Promise((r) => setTimeout(r, 100));
  }
  await browser.close();
  console.log(problems.length ? `\n${problems.length} problems\n` + problems.join("\n") : "\nall good"); process.exit(problems.length ? 1 : 0);
})().catch((e) => { console.error(e, problems); process.exit(1); });
