// A session drawn as the tree of machine values it really is.
// Each command produces a new value; the page asks the server to name every one (POST /branch),
// so any node, not only the previous one, can be checked out later.
import { sessionApi, demoAuth, randomId } from "./api.js";
import { $, el, us, time, notice } from "./ui.js";

const COL = 168, ROW = 84, W = 144, H = 60, PAD = 20;
const FILE = "notes.txt";

export function mountTree(root, { sessionId, auth = demoAuth, existing = false } = {}) {
  root.replaceChildren($("#tpl-tree").content.cloneNode(true));
  const q = (s) => $(s, root);
  const board = q(".tree-board"), scroller = q(".tree-scroll"), say = q(".tree-say"), note = q(".tree-note");
  const seen = q(".tree-file"), facts = q(".tree-facts"), form = q(".tree-form"), input = q(".tree-cmd");
  const bForm = q(".tree-branch"), bName = q(".tree-name"), undoBtn = q(".tree-undo");
  let api = sessionApi(sessionId || randomId("demo-p-"), auth);
  let nodes, head, n, made, busy = false, line = 0;

  const tag = Math.random().toString(36).slice(2, 6);
  function reset() {
    nodes = new Map(); n = 0; made = existing; line = 0;
    head = add(null, existing ? "as opened" : "empty machine");
  }
  function add(parent, label, extra = {}) {
    const node = { id: `n${n++}`, parent, label, names: [], snap: null, exit: 0, ...extra };
    nodes.set(node.id, node);
    return node;
  }

  function place() {
    const kids = new Map();
    for (const v of nodes.values()) { const k = v.parent?.id ?? ""; if (!kids.has(k)) kids.set(k, []); kids.get(k).push(v); }
    let row = 0;
    const stack = [...(kids.get("") || [])].reverse().map((v) => [v, 0, true]);
    while (stack.length) { // depth first; the first child continues its parent's row
      const [v, depth, fresh] = stack.pop();
      if (!fresh) row++;
      v.x = depth; v.y = row;
      const c = kids.get(v.id) || [];
      for (let i = c.length - 1; i >= 0; i--) stack.push([c[i], depth + 1, i === 0]);
    }
    const roots = kids.get("") || [];
    if (roots.length > 1) roots.forEach((v, i) => { if (i) { v.y = ++row; } });
  }

  function draw() {
    place();
    const all = [...nodes.values()];
    const w = PAD * 2 + Math.max(...all.map((v) => v.x)) * COL + W, h = PAD * 2 + Math.max(...all.map((v) => v.y)) * ROW + H;
    const path = new Set();
    for (let v = head; v; v = v.parent) path.add(v);
    const ns = "http://www.w3.org/2000/svg", svg = document.createElementNS(ns, "svg");
    svg.setAttribute("width", w); svg.setAttribute("height", h); svg.setAttribute("aria-hidden", "true");
    const edges = all.filter((v) => v.parent).sort((a, b) => path.has(a) - path.has(b));
    for (const v of edges) {
      const x1 = PAD + v.parent.x * COL + W, y1 = PAD + v.parent.y * ROW + H / 2, x2 = PAD + v.x * COL, y2 = PAD + v.y * ROW + H / 2;
      const p = document.createElementNS(ns, "path"), m = (x1 + x2) / 2;
      p.setAttribute("d", y1 === y2 ? `M${x1} ${y1}H${x2}` : `M${x1} ${y1}H${m}V${y2}H${x2}`);
      if (path.has(v)) p.setAttribute("class", "on");
      svg.append(p);
    }
    const list = el("ul", { class: "tree-nodes" });
    for (const v of all) {
      const here = v === head;
      const b = el("button", {
        type: "button", class: `node${here ? " here" : path.has(v) ? " past" : ""}${v.exit ? " bad" : ""}`, "aria-current": here ? "true" : null, "data-id": v.id, title: v.label,
        disabled: !here && !v.snap,
        "aria-label": `${v.label}${v.names.length ? `, named ${v.names.join(", ")}` : ""}${v.parent ? `, after ${v.parent.label}` : ""}${here ? ". You are here." : v.snap ? ". Check out." : ". Not saved by name, cannot be checked out."}`,
        onclick: () => { if (!here) checkout(v); },
      }, el("span", { class: "node-cmd" }, v.label), el("span", { class: "node-sub" }, v.names.length ? v.names.join(", ") : v.exit ? `exit ${v.exit}` : here ? "you are here" : ""));
      const li = el("li", {}, b);
      li.style.left = `${PAD + v.x * COL}px`; li.style.top = `${PAD + v.y * ROW}px`;
      list.append(li);
    }
    const focusId = document.activeElement?.dataset?.id;
    board.style.width = `${w}px`; board.style.height = `${h}px`;
    board.replaceChildren(svg, list);
    if (focusId) list.querySelector(`[data-id="${focusId}"]`)?.focus({ preventScroll: true });
    const hx = PAD + head.x * COL, hy = PAD + head.y * ROW;
    if (hx < scroller.scrollLeft || hx + W > scroller.scrollLeft + scroller.clientWidth) scroller.scrollLeft = hx + W / 2 - scroller.clientWidth / 2;
    if (hy < scroller.scrollTop || hy + H > scroller.scrollTop + scroller.clientHeight) scroller.scrollTop = hy + H / 2 - scroller.clientHeight / 2;
    undoBtn.disabled = busy || !made || (!head.parent && !existing);
  }

  async function look() {
    const c = await api.read(FILE);
    seen.textContent = c === null ? "(this machine has no such file)" : c || "(empty)";
    return c;
  }
  function fact(label, v) {
    facts.replaceChildren(el("div", {}, el("dt", {}, label), el("dd", {}, us(v))));
  }
  async function guard(fn) {
    if (busy) return;
    busy = true; root.classList.add("working"); notice(note, "");
    for (const b of root.querySelectorAll("form button, .tree-undo, .tree-tries button")) b.disabled = true;
    try { await fn(); }
    catch (e) {
      notice(note, e.status === 429 ? `Too many requests for the moment. Try again in ${Math.ceil(e.retryAfterS ?? 5)} s.`
        : e.status === 401 || e.status === 403 ? "This server keeps session controls for signed-in visitors. Sign in on the console page, then come back."
        : e.status === 404 && made ? "The server no longer has this session. Start over to make another." : `That did not work. ${e.message}`);
    } finally {
      busy = false; root.classList.remove("working");
      for (const b of root.querySelectorAll("form button, .tree-tries button")) b.disabled = false;
      draw();
    }
  }
  async function snap(node) {
    const r = await api.branch(`t${tag}-${node.id}`);
    node.snap = `t${tag}-${node.id}`;
    return time(r, "elapsed");
  }
  async function ensure() {
    if (made) return;
    await api.create(); made = true;
    await snap(head);
  }

  const run = (command, label = command) => guard(async () => {
    await ensure();
    if (!head.snap) await snap(head);
    const r = await api.exec(command);
    head = add(head, label, { exit: Number(r.exit_code) || 0 });
    draw();
    const t = await snap(head);
    fact("Saving that machine took", t);
    await look();
    say.textContent = (r.output || "").trim().slice(0, 500) || `Ran ${label}.`;
  });
  const checkout = (node) => guard(async () => {
    const r = await api.checkout(node.snap);
    head = node; draw();
    fact("Checkout took", time(r, "elapsed"));
    await look();
    say.textContent = `Checked out "${node.label}". The next command starts a new branch from here.`;
  });
  const undo = () => guard(async () => {
    const r = await api.undo();
    if (r.reverted === false) { say.textContent = "The server has nothing left to undo on this line."; return; }
    const from = head.label;
    head = head.parent || add(null, "before it was opened");
    draw();
    fact("Undo took", time(r, "elapsed"));
    await look();
    say.textContent = `Undid "${from}". That machine is still in the tree; select it to go forward again.`;
  });

  /** The server knows branches by name but not their ancestry, so earlier ones are drawn as separate roots. */
  async function load() {
    const st = await api.status();
    for (const b of (st.branches || []).slice(0, 200)) add(null, String(b), { snap: String(b), names: ["saved earlier"] });
    if (st.branches?.length) say.textContent = "Branches saved before this page opened are listed without their ancestry.";
  }

  form.addEventListener("submit", (e) => { e.preventDefault(); const c = input.value.trim(); if (c) { run(c); input.value = ""; } });
  bForm.addEventListener("submit", (e) => {
    e.preventDefault();
    const name = bName.value.trim();
    if (!name) return;
    guard(async () => {
      await ensure();
      const r = await api.branch(name);
      if (!head.names.includes(name)) head.names.push(name);
      head.snap ||= name;
      bName.value = "";
      fact("Branch took", time(r, "elapsed"));
      say.textContent = `This machine is now also called "${name}".`;
    });
  });
  undoBtn.addEventListener("click", undo);
  const tries = q(".tree-tries");
  const Try = (label, fn) => tries.append(el("button", { type: "button", class: "link", onclick: fn }, label));
  Try("Add a line", () => { line++; run(`echo "line ${line}" >> /work/${FILE}`, `add line ${line}`); });
  Try("Reverse the file", () => run(`sort -r /work/${FILE} -o /work/${FILE}`, "reverse lines"));
  Try("Delete everything", () => run("rm -rf /work/*", "rm -rf /work/*"));
  if (!existing) Try("Start over", () => guard(async () => {
    api = sessionApi(randomId("demo-p-"), auth); reset();
    seen.textContent = "(this machine has no such file)"; facts.replaceChildren(); say.textContent = "A new, empty machine.";
  }));
  q(".tree-id").textContent = existing ? `Session ${api.id}` : "";
  reset(); draw();
  if (existing) guard(async () => { await load(); draw(); await look(); });
}
