import "./chrome.js";
import { consoleApi, cookieAuth, demoAuth } from "./api.js";
import { measured } from "./measured.js";
import { $, kib, count, isNum, pollWhileVisible } from "./ui.js";
import { playground } from "./playground.js";
import { grid } from "./grid.js";
import { mountTree } from "./tree.js";
import { postgres } from "./postgres.js";
import { compare } from "./compare.js";
import { cost } from "./cost.js";

playground($("#play"));
// Signed in, the tree uses the console cookie; otherwise the demo token, which the server may limit to /rpc.
const signedIn = consoleApi.me().then((m) => !!m.authenticated, () => false);
mountTree($("#tree-root"), { auth: async () => ((await signedIn) ? cookieAuth() : (await demoAuth()) || {}) });
postgres($("#postgres-panel"));
const setBurst = grid($("#grid-root")), setCost = cost($("#cost-root"));

function apply(s) {
  setBurst(s.burst);
  setCost({ ...measured(), cpu_slowdown: s.cpu_slowdown });
  const bits = [];
  if (isNum(s.machines_running) && isNum(s.machines_asleep)) bits.push(`On this server ${count(s.machines_running)} machines are running and ${count(s.machines_asleep)} are asleep${isNum(s.live_frames_kib) ? `, together holding ${kib(s.live_frames_kib)} of memory` : ""}.`);
  if (isNum(s.boots_per_sec)) bits.push(`It is booting ${count(s.boots_per_sec)} a second${s.capacity_per_sec > 0 ? `; the best it has measured is ${count(s.capacity_per_sec)}` : ""}.`);
  $("#live-stats").textContent = bits.join(" ");
}
document.addEventListener("snowglob:measured", () => setCost(measured()));
consoleApi.stats().then(apply, () => apply({}));
compare($("#compare-root"));
pollWhileVisible($("#live-stats"), 3000, async () => {
  try { apply(await consoleApi.stats()); } catch (e) { return e.status === 404 || e.status === 401 ? false : 20000; }
});
