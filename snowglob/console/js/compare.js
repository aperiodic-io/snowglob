// Comparison table. A cell holds a number the server measured, or says that nobody has measured it.
import { consoleApi } from "./api.js";
import { measured } from "./measured.js";
import { el, us, bytes, isNum, count, NOT_MEASURED } from "./ui.js";

const BASELINE = ["Firecracker microVM", "gVisor", "Docker container", "Native process"];

export async function compare(root) {
  const cmp = await consoleApi.comparison().catch(() => null);
  const draw = () => paint(root, cmp, measured());
  document.addEventListener("snowglob:measured", draw);
  draw();
}

function paint(root, cmp, m) {
  const rows = Array.isArray(cmp?.rows) ? cmp.rows.slice(0, 20) : [];
  const own = rows.find((r) => r.id === "snowglob") || { id: "snowglob", name: "snowglob", cold_p50_us: m?.p50, cold_p95_us: m?.p95, sample_count: m?.n };
  const others = rows.filter((r) => r !== own);
  for (const name of BASELINE) if (!others.some((r) => String(r.name).toLowerCase().startsWith(name.split(" ")[0].toLowerCase()))) others.push({ name });
  others.sort((a, b) => (a.cold_p50_us ?? Infinity) - (b.cold_p50_us ?? Infinity));
  const all = [own, ...others], max = Math.max(...all.map((r) => (isNum(r.cold_p50_us) ? r.cold_p50_us : 0)));
  const cell = (label, v, fmt) => el("td", { class: `num${isNum(v) ? "" : " absent"}`, "data-label": label }, isNum(v) ? fmt(v) : NOT_MEASURED);
  const bar = (r) => {
    if (!isNum(r.cold_p50_us) || !max) return el("td", { class: "bar-cell" });
    const fill = el("div", { class: "bar" });
    fill.style.width = `max(1px, ${(r.cold_p50_us / max) * 100}%)`;
    return el("td", { class: "bar-cell", title: `${r.name}: ${us(r.cold_p50_us)}${isNum(r.sample_count) ? `, ${count(r.sample_count)} runs` : ""}` }, el("div", { class: "bar-track" }, fill));
  };
  root.replaceChildren(
    el("table", { class: "compare" },
      el("caption", { class: "sr-only" }, "Start, resume and idle cost by sandbox technology. Bars share one linear scale."),
      el("thead", {}, el("tr", {}, ["Technology", "Cold start, one linear scale"].map((h) => el("th", { scope: "col" }, h)), ["Median start", "95th", "Next call", "Idle size"].map((h) => el("th", { scope: "col", class: "num" }, h)))),
      el("tbody", {}, all.map((r) => el("tr", { class: r === own ? "own" : null }, el("th", { scope: "row" }, String(r.name)), bar(r),
        cell("Median start", r.cold_p50_us, us), cell("95th", r.cold_p95_us, us), cell("Next call", r.warm_p50_us, us), cell("Idle size", r.idle_bytes, bytes))))),
    el("p", { class: "quiet" }, rows.length
      ? `${cmp.host ? `Measured on ${cmp.host}` : "Measured by this server"}${cmp.measured_at ? `, ${String(cmp.measured_at).slice(0, 10)}` : ""}.${cmp.method ? ` ${cmp.method}` : ""} Nothing here is copied from a vendor's page.`
      : `${m ? `The snowglob row is the median of ${count(m.n)} boots this page has just watched. ` : ""}This server has published no side-by-side run yet, so the other rows stay empty. We do not fill them from vendors' pages.`));
}
