// Prepare a machine once, try several ideas from that point, keep the best. Run `npm run build` in ../typescript first.
import { Snowglob, Unsupported } from "../typescript/dist/esm/index.js";

const snowglob = new Snowglob();

// Three ways to make a slow function fast. In real life a model would write them.
const ideas = {
  cache: "from functools import cache\n@cache\ndef fib(n): return n if n < 2 else fib(n - 1) + fib(n - 2)\n",
  loop: "def fib(n):\n    a, b = 0, 1\n    for _ in range(n): a, b = b, a + b\n    return a\n",
  wrong: "def fib(n): return round(1.618034 ** n / 5 ** 0.5)\n",
};

const bench = `
import timeit, importlib.util
from fib import fib
assert [fib(n) for n in (1, 10, 50)] == [1, 55, 12586269025], "wrong answer"
def fresh():
    spec = importlib.util.spec_from_file_location("f", "fib.py"); m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m); return m.fib(200)
print(min(timeit.repeat(fresh, number=20, repeat=3)))
`;

const attempt = (code) => async (m) => {
  await m.write("fib.py", code);
  const r = await m.exec("python3 bench.py", { timeoutMs: 30_000, check: true });
  return Number(r.output);
};

await snowglob.withMachine(async (m) => {
  await m.write("bench.py", bench);
  const attempts = Object.values(ideas).map(attempt);

  // In parallel on machines of their own if the server can fork, else one after another on this one.
  let outcomes, keep, parallel;
  try {
    const forks = await m.fork(attempts.length);
    outcomes = await forks.run(attempts);
    keep = (i) => forks.keep(i);
    parallel = forks.parallel;
  } catch (e) {
    if (!(e instanceof Unsupported)) throw e;
    const x = await m.explore(attempts);
    outcomes = x.outcomes;
    parallel = x.parallel;
    keep = async (i) => (await x.keep(i), m);
  }

  console.log(parallel ? "tried in parallel" : "tried one after another: this server cannot fork");
  const names = Object.keys(ideas);
  const times = outcomes.map((o) => (o.status === "fulfilled" ? o.value : Infinity));
  outcomes.forEach((o, i) => console.log(names[i].padEnd(6), o.status === "fulfilled" ? `${(o.value * 1e3).toFixed(2)} ms`
    : `failed: ${o.reason.message.split("\n").at(-1)}`));

  const best = times.indexOf(Math.min(...times));
  if (times[best] === Infinity) throw new Error("no idea worked");
  const winner = await keep(best);
  console.log(`kept ${names[best]}:\n${await winner.readText("fib.py")}`);
  if (winner !== m) await winner.delete();
});
