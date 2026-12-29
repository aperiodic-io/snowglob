// Postgres panel: a service that is stored data until a connection arrives.
import { listServices, sessionServices, sessionApi, cookieAuth } from "./api.js";
import { $, el, us, time, kib, count, copy, notice, pollWhileVisible, NOT_MEASURED } from "./ui.js";

export function serviceFacts(s) {
  const rows = [["Wakes", count(s.wake_count)], ["Last wake", s.wake_count > 0 ? us(time(s, "last_wake")) : NOT_MEASURED], ["Last sleep", s.wake_count > 0 ? us(time(s, "last_sleep")) : NOT_MEASURED], ["Memory kept", kib(s.ram_kib)], ["Disk kept", kib(s.disk_kib)]];
  return el("dl", { class: "facts" }, rows.map(([k, v]) => el("div", {}, el("dt", {}, k), el("dd", {}, v))));
}
export const stateOf = (s) => (s.state === "awake" || s.state === "asleep" ? s.state : "unknown");

export function postgres(root) {
  const box = $("#pg-body", root), result = $("#pg-result", root), form = $("#pg-form", root), sql = $("#pg-sql", root);
  let built = null, live = null;

  function build(s) {
    const lamp = el("span", { class: "state-dot" }), word = el("strong", { class: "state-word" });
    const facts = el("div");
    const connect = s.address;
    const btn = el("button", { type: "button", class: "copy", onclick: () => copy(connect, btn) }, "Copy");
    box.replaceChildren(
      el("p", { class: "state", role: "status" }, lamp, word),
      el("div", { class: "code" }, el("pre", { tabindex: "0" }, `psql "${connect}"`), btn),
      facts);
    built = { id: s.session_id, lamp, word, facts, connect };
  }
  function paint(s) {
    live = s;
    if (!built || built.id !== s.session_id || built.connect !== s.address) build(s);
    const st = stateOf(s);
    if (root.dataset.state !== st) {
      root.dataset.state = st;
      built.word.textContent = st === "awake" ? "Awake" : st === "asleep" ? "Asleep: no process, no thread, only data" : "State not reported";
    }
    built.facts.replaceChildren(serviceFacts(s));
    form.hidden = false;
  }
  const absent = (text) => { root.dataset.state = "absent"; form.hidden = true; built = null; box.replaceChildren(el("p", { class: "quiet" }, text)); };

  const poll = pollWhileVisible(root, 2000, async () => {
    try {
      const list = live ? await sessionServices(live.session_id) : await listServices();
      const s = list.find((x) => x.postgres);
      if (s) return paint(s);
      live = null;
      absent("No Postgres is running on this server yet. The quickstart shows how to start one.");
      return 10000;
    } catch (e) {
      if (e.status === 401 || e.status === 403) { absent("Sign in on the console page to see this server's databases here."); return false; }
      if (e.status === 404) { live = null; return 4000; }
      if (!built) absent("The state of the database could not be read. Trying again.");
      return e.retryAfterS ? e.retryAfterS * 1000 : 8000;
    }
  });

  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const b = $("button", form), wasAsleep = stateOf(live) === "asleep";
    b.disabled = true;
    try {
      // The statement travels in the environment, so it needs no shell quoting.
      const r = await sessionApi(live.session_id, cookieAuth).exec('psql -U postgres -c "$SNOWGLOB_SQL"', { SNOWGLOB_SQL: sql.value });
      result.replaceChildren(
        el("div", { class: "code" }, el("pre", { tabindex: "0" }, String(r.output || "(no output)").slice(0, 20000))),
        el("p", { class: "quiet" }, `${wasAsleep ? "It was asleep. Waking it" : "Reaching it"} took ${us(time(r, "summon"))}; psql and the query ran for ${us(time(r, "exec"))}.${r.exit_code ? ` Exit code ${r.exit_code}.` : ""}`));
    } catch (err) {
      notice(result, err.status === 429 ? `Too many queries for the moment. Try again in ${Math.ceil(err.retryAfterS ?? 5)} s.` : err.message);
    } finally { b.disabled = false; poll(); }
  });
}
