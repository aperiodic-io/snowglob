// A test runner small enough to run in Node, Bun, Deno and browsers alike.
const tests = [];
export const test = (name, fn) => tests.push([name, fn]);

export class Skip extends Error {}

export function eq(got, want, note = "") {
  const [a, b] = [got, want].map((x) => JSON.stringify(x, (_, v) => (v === undefined ? "__undefined" : v)));
  if (a !== b) throw new Error(`${note} got ${a?.slice(0, 500)}, expected ${b?.slice(0, 500)}`);
}

export function ok(x, note = "condition does not hold") {
  if (!x) throw new Error(note);
}

/** `kind` is a class, or the exact value that must be thrown. Returns what was thrown. */
export async function throws(kind, fn) {
  let e;
  try {
    await fn();
  } catch (x) {
    e = x;
    if (typeof kind === "function" ? e instanceof kind : e === kind) return e;
    throw new Error(`threw ${e?.stack ?? e} instead of ${kind.name ?? kind}`);
  }
  throw new Error(`did not throw ${kind.name ?? kind}`);
}

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function run(log, only = "") {
  const out = { passed: 0, failed: 0, skipped: 0 };
  const chosen = tests.filter(([n]) => n.includes(only));
  let next = 0;
  await Promise.all(Array.from({ length: 6 }, async () => {
    while (next < chosen.length) {
      const [name, fn] = chosen[next++];
      let timer;
      try {
        await Promise.race([fn(), new Promise((_, no) => (timer = setTimeout(() => no(new Error("took over 30 s")), 30_000)))]);
        out.passed++;
      } catch (e) {
        if (e instanceof Skip) {
          out.skipped++;
          log(`skip ${name}: ${e.message}`);
        } else {
          out.failed++;
          log(`FAIL ${name}: ${e?.stack ?? e}`);
        }
      } finally {
        clearTimeout(timer);
      }
    }
  }));
  return out;
}
