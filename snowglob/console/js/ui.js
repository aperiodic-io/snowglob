// DOM and formatting helpers. Server data only ever reaches the page through textContent.
export const $ = (sel, root = document) => root.querySelector(sel);

export function el(tag, props = {}, ...kids) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue;
    if (k === "class") node.className = v;
    else if (k.startsWith("on")) node.addEventListener(k.slice(2), v);
    else if (k === "value" || k === "disabled" || k === "checked") node[k] = v;
    else node.setAttribute(k, v === true ? "" : String(v));
  }
  node.append(...kids.flat().filter((c) => c != null && c !== false).map((c) => (c instanceof Node ? c : String(c))));
  return node;
}

export const NOT_MEASURED = "not measured";
const num = (v) => (typeof v === "number" && Number.isFinite(v) ? v : null);
export const isNum = (v) => num(v) !== null;

/** Microseconds to {value, unit}; null when the server did not measure it. */
export function splitUs(us) {
  if (num(us) === null || us < 0) return null;
  if (us > 0 && us < 1) return { value: String(Math.max(1, Math.round(us * 1000))), unit: "ns" };
  if (us < 1000) return { value: us < 10 && us % 1 ? us.toFixed(1) : String(Math.round(us)), unit: "µs" };
  if (us < 1e6) {
    const ms = us / 1000;
    return { value: ms < 10 ? ms.toFixed(2) : ms < 100 ? ms.toFixed(1) : String(Math.round(ms)), unit: "ms" };
  }
  return { value: (us / 1e6).toFixed(2), unit: "s" };
}
export function us(v) { const s = splitUs(v); return s ? `${s.value} ${s.unit}` : NOT_MEASURED; }
export function count(v) { return num(v) === null ? NOT_MEASURED : Math.round(v).toLocaleString("en-US"); }
export function kib(v) {
  if (num(v) === null) return NOT_MEASURED;
  if (v < 1024) return `${Math.round(v)} KiB`;
  if (v < 1048576) return `${(v / 1024).toFixed(1)} MiB`;
  return `${(v / 1048576).toFixed(2)} GiB`;
}
export function bytes(v) { return num(v) === null ? NOT_MEASURED : v < 1024 ? `${v} B` : kib(v / 1024); }
export function ago(secs) {
  if (num(secs) === null) return "unknown";
  if (secs < 90) return `${Math.round(secs)} s`;
  if (secs < 5400) return `${Math.round(secs / 60)} min`;
  if (secs < 129600) return `${Math.round(secs / 3600)} h`;
  return `${Math.round(secs / 86400)} days`;
}

/** One timing in microseconds, from the nanosecond field when the server sent it. */
export const time = (o, name) => (num(o?.[`${name}_ns`]) !== null ? o[`${name}_ns`] / 1000 : num(o?.[`${name}_us`]));

/** Fill a readout element: <div class="readout"><dt/><dd/></div>. */
export function setReadout(dd, parts) {
  if (!parts) return dd.replaceChildren(el("span", { class: "absent" }, NOT_MEASURED));
  dd.replaceChildren(parts.value, parts.unit ? el("span", { class: "unit" }, parts.unit) : "");
}

export const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
export const coarse = matchMedia("(pointer: coarse), (max-width: 640px)");

export function notice(target, text, kind = "bad") {
  target.replaceChildren(...(text ? [el("p", { class: `notice notice-${kind}` }, text)] : []));
}

export async function copy(text, button) {
  const old = button.textContent;
  try {
    await navigator.clipboard.writeText(text);
    button.textContent = "Copied";
  } catch {
    button.textContent = "Select and copy by hand";
  }
  setTimeout(() => { button.textContent = old; }, 1600);
}

/** Run fn every ms while the page is visible and the element is near the viewport. Never overlaps itself. */
export function pollWhileVisible(node, ms, fn) {
  let near = false, timer = null, busy = false;
  const tick = async () => {
    clearTimeout(timer);
    if (!near || document.hidden || busy) return;
    busy = true;
    let next;
    try { next = await fn(); } catch { next = 30000; } finally { busy = false; }
    if (next !== false) timer = setTimeout(tick, typeof next === "number" ? next : ms);
  };
  new IntersectionObserver((es) => { near = es[es.length - 1].isIntersecting; if (near) tick(); }, { rootMargin: "300px" }).observe(node);
  document.addEventListener("visibilitychange", tick);
  return tick;
}

/** Size a canvas to its box at device resolution. */
export function fitCanvas(canvas) {
  const r = canvas.getBoundingClientRect(), d = devicePixelRatio || 1;
  const w = Math.round(r.width * d), h = Math.round(r.height * d);
  if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
  const ctx = canvas.getContext("2d");
  ctx.setTransform(d, 0, 0, d, 0, 0);
  ctx.clearRect(0, 0, r.width, r.height);
  return { ctx, w: r.width, h: r.height };
}
