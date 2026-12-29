// The live tests in Chromium. The server sends no CORS headers, so the page comes from a proxy in front of it.
import { readFile } from "node:fs/promises";
import http from "node:http";
import { createRequire } from "node:module";

const upstream = new URL(process.env.SNOWGLOB_URL);
const page = `<script type="module">
  import * as sdk from "/dist/esm/index.js";
  import { run } from "/test/harness.mjs";
  import { live } from "/test/live.mjs";
  live(sdk, { apiKey: ${JSON.stringify(process.env.SNOWGLOB_API_KEY)} });
  const log = [];
  window.outcome = run((m) => log.push(m)).then((r) => ({ ...r, log }));
</script>`;
const server = http.createServer(async (q, r) => {
  if (q.url === "/") return r.setHeader("Content-Type", "text/html").end(page);
  if (/^\/(dist|test)\/[\w./-]+js$/.test(q.url)) {
    return r.setHeader("Content-Type", "text/javascript").end(await readFile(new URL(`..${q.url}`, import.meta.url)));
  }
  const p = http.request({ host: upstream.hostname, port: upstream.port, method: q.method, path: q.url, headers: q.headers },
    (a) => a.on("error", () => r.destroy()).pipe(r.writeHead(a.statusCode, a.headers)));
  p.on("error", () => r.destroy());
  r.on("close", () => p.destroy());
  q.pipe(p);
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const { chromium } = createRequire(import.meta.url)("playwright");
const browser = await chromium.launch();
const tab = await browser.newPage();
tab.on("pageerror", (e) => console.log(e));
await tab.goto(`http://127.0.0.1:${server.address().port}/`);
await tab.waitForFunction("window.outcome");
const r = await tab.evaluate("window.outcome");
await browser.close();
for (const m of r.log) console.log(m);
console.log(`${r.passed} passed, ${r.failed} failed, ${r.skipped} skipped`);
process.exit(r.failed ? 1 : 0);
