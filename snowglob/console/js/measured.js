// Boot times this page has itself received from the server. A burst outweighs single runs.
let runs = [], burst = null;
export const measured = () => {
  if (burst) return burst;
  if (!runs.length) return null;
  const s = [...runs].sort((a, b) => a - b);
  return { p50: s[Math.floor((s.length - 1) / 2)], p95: s.length >= 20 ? s[Math.floor((s.length - 1) * 0.95)] : null, n: s.length };
};
const tell = () => document.dispatchEvent(new Event("snowglob:measured"));
export function sawBoots(list) {
  runs = runs.concat(list.filter((v) => typeof v === "number")).slice(-500);
  tell();
}
export function sawBurst(b) { if (typeof b.p50 === "number") { burst = b; tell(); } }
