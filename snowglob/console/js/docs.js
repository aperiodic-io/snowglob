import "./chrome.js";
import { consoleApi } from "./api.js";
import { count, isNum } from "./ui.js";

// Limits belong to an account, so they show only for a signed-in visitor.
consoleApi.me().then((m) => {
  for (const n of document.querySelectorAll("[data-limit]")) {
    const v = m.user?.limits?.[n.dataset.limit];
    if (isNum(v)) n.textContent = count(v);
  }
}).catch(() => {});

const links = new Map([...document.querySelectorAll(".toc a")].map((a) => [a.hash.slice(1), a]));
const io = new IntersectionObserver((es) => {
  for (const e of es) if (e.isIntersecting) {
    links.forEach((a) => a.removeAttribute("aria-current"));
    links.get(e.target.id)?.setAttribute("aria-current", "location");
  }
}, { rootMargin: "-10% 0px -75% 0px" });
for (const id of links.keys()) { const n = document.getElementById(id); if (n) io.observe(n); }
