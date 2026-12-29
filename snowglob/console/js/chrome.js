// Shared page chrome: theme switch, connection strip, mock-data strip, the lamp in the logo, copy buttons.
import { $, el, copy } from "./ui.js";

const root = document.documentElement;
const btn = $("#theme");
const order = ["system", "light", "dark"];
const current = () => root.dataset.theme || "system";
const paint = () => { btn.textContent = `Theme: ${current()}`; };
if (btn) {
  btn.addEventListener("click", () => {
    const next = order[(order.indexOf(current()) + 1) % 3];
    if (next === "system") delete root.dataset.theme; else root.dataset.theme = next;
    try { next === "system" ? localStorage.removeItem("snowglob-theme") : localStorage.setItem("snowglob-theme", next); } catch { /* fine */ }
    paint();
    document.dispatchEvent(new Event("snowglob:theme"));
  });
  paint();
}

const strips = $("#strips");
function strip(id, text, show) {
  let n = document.getElementById(id);
  if (show && !n) strips.append(el("p", { id, class: `strip ${id}` }, text));
  if (!show && n) n.remove();
}
document.addEventListener("snowglob:mock", () => strip("strip-mock", "Mock server: every number on this page is made up for development, not measured.", true));
document.addEventListener("snowglob:offline", () => strip("strip-offline", "The snowglob server cannot be reached. Nothing you typed is lost; the page keeps trying.", true));
document.addEventListener("snowglob:online", () => strip("strip-offline", "", false));
addEventListener("offline", () => strip("strip-offline", "You are offline. Machines cannot be started until the connection returns.", true));
addEventListener("online", () => strip("strip-offline", "", false));

const lamp = $("#lamp");
document.addEventListener("snowglob:busy", (e) => lamp && lamp.classList.toggle("lit", e.detail > 0));

for (const pre of document.querySelectorAll("pre[data-copy]")) {
  const code = pre.textContent;
  const b = el("button", { type: "button", class: "copy", onclick: () => copy(code.replaceAll("https://HOST", location.origin), b) }, "Copy");
  pre.textContent = code.replaceAll("https://HOST", location.origin);
  const box = el("div", { class: "code" });
  pre.replaceWith(box);
  pre.tabIndex = 0;
  box.append(pre, b);
}
for (const n of document.querySelectorAll("[data-host]")) n.textContent = location.origin;
