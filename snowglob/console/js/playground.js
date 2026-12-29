// The live playground: each edit runs in a machine that did not exist before the keystroke.
import { runPython } from "./api.js";
import { sawBoots } from "./measured.js";
import { $, el, us, time, splitUs, setReadout, notice, coarse, reducedMotion, fitCanvas } from "./ui.js";

const WINDOW_MS = 60000;
const PROGRAMS = [
  { label: "Hello", keep: false, code: `import platform, os\nprint("pid", os.getpid(), "on", platform.machine())\nprint(sum(n * n for n in range(1000)))` },
  { label: "Look around", keep: false, code: `import os\nprint("uid", os.getuid(), "cwd", os.getcwd())\nprint("root holds", sorted(os.listdir("/")))\nprint(open("/proc/self/maps").readline().strip())` },
  { label: "Leave a trace", keep: true, code: `import sqlite3\ndb = sqlite3.connect("/work/visits.db")\ndb.execute("create table if not exists visit(id integer primary key)")\ndb.execute("insert into visit default values")\ndb.commit()\nprint("visits so far:", db.execute("select count(*) from visit").fetchone()[0])` },
];

export function playground(root) {
  const editor = $("#code", root), out = $("#output", root), outTitle = $("#output-title", root);
  const note = $("#run-note", root), say = $("#run-say", root), button = $("#boot", root);
  const modes = { fresh: $("#mode-fresh", root), keep: $("#mode-keep", root) };
  const rd = { boot: $("#r-boot", root), exec: $("#r-exec", root), save: $("#r-save", root), total: $("#r-total", root) };

  let keep = false, sessionId, epoch = 0, seq = 0, shown = 0, inFlight = 0, pending = false, blockedUntil = 0, retry, sayTimer;
  const lives = []; // {at, us}

  async function run() {
    if (inFlight >= (keep ? 1 : 6) || Date.now() < blockedUntil) { pending = true; return; }
    pending = false;
    const code = editor.value;
    if (!code.trim()) return;
    const n = ++seq, mine = epoch;
    inFlight++;
    root.classList.add("running");
    const t0 = performance.now();
    try {
      const r = await runPython(code, { keep, sessionId });
      const wall = (performance.now() - t0) * 1000;
      const alive = ["summon", "exec", "vanish", "wal_sync"].reduce((a, k) => a + (time(r, k) || 0), 0);
      lives.push({ at: Date.now(), us: alive });
      sawBoots([time(r, "summon")]);
      drawLife();
      if (mine === epoch && keep) sessionId = r.session_id;
      if (n > shown && mine === epoch) { shown = n; show(r, wall); }
    } catch (e) {
      if (e.status === 429) {
        const wait = e.retryAfterS ?? 4;
        blockedUntil = Date.now() + wait * 1000;
        pending = true;
        clearTimeout(retry);
        retry = setTimeout(countdown, 0);
      } else if (n > shown && mine === epoch) {
        shown = n;
        notice(note, e.status === 401 || e.status === 403 ? "This server keeps its demo private. Sign in on the console page, then come back." : e.status === 0 ? `${e.message} Your program is still here; edit it to try again.` : e.message);
      }
    } finally {
      inFlight--;
      if (!inFlight) root.classList.remove("running");
      if (pending && Date.now() >= blockedUntil) run();
    }
  }
  function countdown() {
    const left = Math.ceil((blockedUntil - Date.now()) / 1000);
    if (left <= 0) { notice(note, ""); if (pending) run(); return; }
    notice(note, `The demo allowance is spent for the moment. Your latest edit runs in ${left} s.`, "wait");
    retry = setTimeout(countdown, 250);
  }

  function show(r, wall) {
    const failed = Number(r.exit_code) !== 0;
    out.textContent = r.output || "(no output)";
    out.classList.toggle("failed", failed);
    outTitle.textContent = failed ? `Output, exit code ${r.exit_code}` : "Output";
    if (Date.now() >= blockedUntil) notice(note, "");
    setReadout(rd.boot, splitUs(time(r, "summon")));
    setReadout(rd.exec, splitUs(time(r, "exec")));
    setReadout(rd.save, splitUs(time(r, "wal_sync")));
    setReadout(rd.total, splitUs(wall));
    // Announce once the typing settles, not on every keystroke.
    clearTimeout(sayTimer);
    sayTimer = setTimeout(() => { say.textContent = `${failed ? "Failed. " : ""}Booted in ${us(time(r, "summon"))}. ${String(r.output || "").slice(0, 300)}`; }, 900);
  }

  function setMode(k) {
    if (keep !== k) { keep = k; sessionId = undefined; epoch++; }
    modes.fresh.setAttribute("aria-pressed", String(!keep));
    modes.keep.setAttribute("aria-pressed", String(keep));
    $("#mode-note", root).textContent = keep
      ? "One machine: files in /work carry over, and between runs it is stored as data."
      : "A different machine each run: nothing carries over.";
  }
  modes.fresh.addEventListener("click", () => { setMode(false); run(); });
  modes.keep.addEventListener("click", () => { setMode(true); run(); });
  editor.addEventListener("input", run);

  const picks = $("#programs", root);
  for (const p of PROGRAMS) {
    picks.append(el("button", { type: "button", class: "link", onclick: () => { setMode(p.keep); editor.value = p.code; run(); } }, p.label));
  }

  // Press for one, hold for many. Same behaviour for pointer and for Space/Enter.
  let delay, repeat;
  const stop = () => { clearTimeout(delay); clearInterval(repeat); delay = repeat = undefined; button.classList.remove("held"); };
  const start = () => {
    stop(); run();
    delay = setTimeout(() => { button.classList.add("held"); repeat = setInterval(run, 120); }, 350);
  };
  let handled = false;
  button.addEventListener("pointerdown", (e) => { if (e.button === 0) { handled = true; start(); } });
  for (const t of ["pointerup", "pointerleave", "pointercancel", "blur"]) button.addEventListener(t, stop);
  for (const t of ["pointerleave", "pointercancel"]) button.addEventListener(t, () => { handled = false; });
  button.addEventListener("contextmenu", (e) => e.preventDefault());
  button.addEventListener("keydown", (e) => {
    if (e.key !== " " && e.key !== "Enter") return;
    e.preventDefault();
    if (!e.repeat) start();
  });
  button.addEventListener("keyup", (e) => { if (e.key === " " || e.key === "Enter") { e.preventDefault(); stop(); } });
  button.addEventListener("click", () => { if (!handled) run(); handled = false; }); // assistive tech sends click alone
  document.addEventListener("visibilitychange", () => { if (document.hidden) stop(); });

  // ---- the last minute, to scale ----
  const canvas = $("#life", root), cap = $("#life-cap", root), probe = $("#life-probe", root);
  function drawLife() {
    const now = Date.now();
    while (lives.length && now - lives[0].at > WINDOW_MS) lives.shift();
    const { ctx, w, h } = fitCanvas(canvas);
    ctx.fillStyle = getComputedStyle(canvas).color;
    let sum = 0;
    for (const l of lives) {
      const trueW = (l.us / 1000 / WINDOW_MS) * w;
      ctx.fillRect(w - ((now - l.at) / WINDOW_MS) * w - trueW, 0, Math.max(1, trueW), h);
      sum += l.us;
    }
    if (!lives.length) { cap.textContent = "No machine has existed in the last 60 seconds."; return; }
    const px = (sum / lives.length / 1000 / WINDOW_MS) * w;
    cap.textContent = `${lives.length} ${lives.length === 1 ? "machine" : "machines"} in 60 seconds, alive for ${us(sum)} in total: ${((sum / 6e7) * 100).toPrecision(2)}% of the strip.`
      + (px < 1 ? ` Marks are widened to 1 pixel; to scale, one would be ${px < 0.01 ? px.toFixed(3) : px.toFixed(2)} pixels.` : "");
  }
  canvas.addEventListener("pointermove", (e) => {
    const r = canvas.getBoundingClientRect(), t = Date.now() - (1 - (e.clientX - r.left) / r.width) * WINDOW_MS;
    const best = lives.reduce((a, l) => (!a || Math.abs(l.at - t) < Math.abs(a.at - t) ? l : a), null);
    probe.textContent = best && Math.abs(best.at - t) < 1500 ? `${((Date.now() - best.at) / 1000).toFixed(0)} s ago: alive ${us(best.us)}` : "";
  });
  canvas.addEventListener("pointerleave", () => { probe.textContent = ""; });
  let last = 0;
  setInterval(() => {
    if (document.hidden || Date.now() - last < (reducedMotion.matches ? 3000 : 500)) return;
    last = Date.now(); drawLife();
  }, 500);
  new ResizeObserver(drawLife).observe(canvas);
  document.addEventListener("snowglob:theme", drawLife);

  const words = () => {
    modes.fresh.textContent = coarse.matches ? "New per edit" : "New machine per keystroke";
  };
  coarse.addEventListener("change", words); words();
  editor.value = PROGRAMS[0].code;
  setMode(false);
  drawLife();
  run();
}
