// What waiting costs: machine-hours kept alive versus machine-hours used. Rates are the visitor's own.
import { $, us, isNum, setReadout } from "./ui.js";

export function cost(root) {
  const f = (id) => $(`#c-${id}`, root);
  const inputs = ["agents", "wait", "turns", "slow", "rate"];
  let boot = null;
  const hours = (h) => (h >= 100 ? { value: Math.round(h).toLocaleString("en-US"), unit: "h" } : h >= 1 ? { value: h.toFixed(1), unit: "h" } : h * 60 >= 1 ? { value: (h * 60).toFixed(1), unit: "min" } : { value: (h * 3600).toFixed(1), unit: "s" });
  const money = (v) => v.toLocaleString("en-US", { style: "currency", currency: "USD", maximumFractionDigits: v < 100 ? 2 : 0 });

  function calc() {
    const v = Object.fromEntries(inputs.map((i) => [i, Number(f(i).value)]));
    f("agents-out").textContent = v.agents.toLocaleString("en-US");
    f("wait-out").textContent = `${v.wait}%`;
    f("turns-out").textContent = v.turns.toLocaleString("en-US");
    f("slow-out").textContent = `${v.slow}×`;
    const kept = v.agents * 24, work = kept * (1 - v.wait / 100) * v.slow;
    const boots = isNum(boot) ? (v.agents * 24 * v.turns * boot) / 3.6e9 : null;
    const used = work + (boots || 0);
    setReadout(f("kept"), hours(kept));
    setReadout(f("used"), hours(used));
    const top = Math.max(kept, used) || 1;
    f("kept-bar").style.width = `max(1px, ${(kept / top) * 100}%)`;
    f("used-bar").style.width = `max(1px, ${(used / top) * 100}%)`;
    const rate = f("rate").value !== "" && v.rate >= 0 ? v.rate : null;
    f("kept-cost").textContent = rate === null ? "" : `${money(kept * rate)} a day`;
    f("used-cost").textContent = rate === null ? "" : `${money(used * rate)} a day`;
    f("verdict").textContent = used < kept
      ? `Stored while waiting, the same work needs ${(kept / used).toFixed(1)} times fewer machine-hours.${v.slow === 1 ? " That assumes no CPU slowdown; raise the slider to the one you see." : ""}`
      : "At this slowdown, snowglob uses more machine-hours than staying on. Compute-heavy agents belong on native CPUs.";
    f("boots").textContent = boots === null
      ? "No boot has been measured on this page yet, so boots are left out of the sum."
      : `Includes ${(v.agents * 24 * v.turns).toLocaleString("en-US")} boots a day at ${us(boot)}, the median this page has measured: ${hours(boots).value} ${hours(boots).unit} in all.`;
  }
  for (const i of inputs) f(i).addEventListener("input", calc);
  let touched = false;
  f("slow").addEventListener("input", () => { touched = true; });
  calc();
  return (m) => {
    boot = isNum(m?.p50) ? m.p50 : null;
    if (isNum(m?.cpu_slowdown)) {
      f("slow-note").textContent = `This server measured ${m.cpu_slowdown.toFixed(1)}× on its CPU benchmark. Your work will differ.`;
      if (!touched) f("slow").value = m.cpu_slowdown;
    }
    calc();
  };
}
