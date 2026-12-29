// Boot N machines at once and replay when each one finished, at true speed.
import { consoleApi } from "./api.js";
import { sawBurst } from "./measured.js";
import { $, el, us, time, count, notice, reducedMotion, fitCanvas } from "./ui.js";

export function grid(root) {
  const go = $("#grid-go", root), again = $("#grid-again", root), slow = $("#grid-slow", root);
  const canvas = $("#grid-canvas", root), text = $("#grid-text", root), note = $("#grid-note", root), facts = $("#grid-facts", root);
  let cfg = null, result = null, coolUntil = 0, busy = false, frame, timer;

  const offsets = (r) => {
    const n = r.samples_ns?.length || r.samples_us?.length || r.count || 0, wall = Number(r.wall_us) || 0;
    // done_us[i] is when machine i finished, measured from the start of the request.
    if (Array.isArray(r.done_us) && r.done_us.length === n) return { t: [...r.done_us].sort((a, b) => a - b), exact: true };
    return { t: Array.from({ length: n }, (_, i) => ((i + 1) / n) * wall), exact: false };
  };

  function draw(lit) {
    const n = result ? result.off.t.length : cfg?.max_count || 0;
    const { ctx, w, h } = fitCanvas(canvas);
    if (!n) return;
    const cols = Math.max(1, Math.ceil(Math.sqrt((n * w) / h))), rows = Math.ceil(n / cols);
    const cell = Math.min(w / cols, h / rows), size = Math.max(1, cell - Math.max(1, Math.round(cell * 0.28)));
    const cs = getComputedStyle(canvas), on = cs.color, off = cs.getPropertyValue("--unlit");
    for (let i = 0; i < n; i++) {
      ctx.fillStyle = i < lit ? on : off;
      ctx.fillRect((i % cols) * cell, Math.floor(i / cols) * cell, size, size);
    }
  }
  function play(slowdown) {
    cancelAnimationFrame(frame);
    const { t } = result.off;
    if (reducedMotion.matches) return draw(t.length);
    const t0 = performance.now();
    const step = (now) => {
      const elapsed = ((now - t0) * 1000) / slowdown;
      let lit = 0;
      while (lit < t.length && t[lit] <= elapsed) lit++;
      draw(lit);
      if (lit < t.length) frame = requestAnimationFrame(step);
    };
    draw(0);
    frame = requestAnimationFrame(step);
  }

  function label() {
    clearTimeout(timer);
    const left = Math.ceil((coolUntil - Date.now()) / 1000);
    go.disabled = busy || left > 0;
    go.textContent = busy ? `Booting ${count(cfg.max_count)}` : left > 0 ? `Ready again in ${left} s` : `Boot ${count(cfg.max_count)} machines`;
    if (left > 0) timer = setTimeout(label, 250);
  }

  go.addEventListener("click", async () => {
    busy = true; label(); notice(note, "");
    try {
      const r = await consoleApi.burst(cfg.max_count);
      r.off = offsets(r);
      result = r;
      const q = (k) => time({ s_ns: r.summon_ns?.[k], s_us: r.summon_us?.[k] }, "s");
      sawBurst({ p50: q("p50"), p95: q("p95"), n: (r.count ?? 0) - (r.failed || 0) });
      coolUntil = Date.now() + (cfg.cooldown_s || 0) * 1000;
      again.hidden = slow.hidden = false;
      const okay = (r.count ?? r.off.t.length) - (r.failed || 0);
      text.textContent = `${count(okay)} machines booted, made their first system call and were dropped, all within ${us(r.wall_us)}.`
        + (r.failed ? ` ${count(r.failed)} failed.` : "")
        + (r.off.exact ? " The dots light at the moment each machine finished." : " The server reported no per-machine finish times, so the dots are spread evenly over that time.");
      facts.replaceChildren(...[["Median boot", us(q("p50"))], ["99th percentile", us(q("p99"))], ["Slowest boot", us(q("max"))],
        ...Object.entries(r.hosts || {}).slice(0, 6).map(([h, n]) => [`On ${h}`, count(n)])]
        .map(([k, v]) => el("div", {}, el("dt", {}, k), el("dd", {}, v))));
      play(1);
    } catch (e) {
      if (e.status === 429) coolUntil = Date.now() + (e.retryAfterS ?? cfg.cooldown_s ?? 10) * 1000;
      else notice(note, e.status === 401 || e.status === 403 ? "Sign in on the console page to run this." : `The burst did not run. ${e.message}`);
    } finally { busy = false; label(); }
  });
  again.addEventListener("click", () => play(1));
  slow.addEventListener("click", () => play(100));
  new ResizeObserver(() => { if (cfg) draw(result ? result.off.t.length : 0); }).observe(canvas);
  document.addEventListener("snowglob:theme", () => cfg && draw(result ? result.off.t.length : 0));

  return (burst) => {
    if (!(burst?.max_count > 0)) {
      if (!cfg) { go.disabled = true; go.textContent = "Not enabled here"; text.textContent = "This server does not offer the burst demo."; }
      return;
    }
    const first = !cfg;
    cfg = burst;
    if (first) { text.textContent = `Each dot will be one machine. Press the button to boot all ${count(cfg.max_count)} together.`; label(); draw(0); }
  };
}
