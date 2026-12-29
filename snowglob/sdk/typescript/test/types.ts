// Checked by the compiler, never run.
import { Snowglob, type Machine, type Result } from "../dist/esm/index.js";

type Same<A, B> = (<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2 ? true : false;
function is<_T extends true>(): void {}

export async function check(snowglob: Snowglob, signal: AbortSignal | undefined): Promise<void> {
  await using m = await snowglob.machine({ template: "default", signal });
  const x = await m.explore(["make", async (m: Machine) => (await m.read("f")).length, () => "a"]);
  is<Same<typeof x.outcomes, [PromiseSettledResult<Result>, PromiseSettledResult<number>, PromiseSettledResult<string>]>>();
  const names: string[] = ["a", "b"];
  const y = await m.explore(names);
  is<Same<(typeof y.outcomes)[number], PromiseSettledResult<Result>>>();
  await using forks = await m.fork(2);
  const z = await forks.run(["a", (m) => m.id]);
  is<Same<(typeof z)[1], PromiseSettledResult<string>>>();
  for await (const { type, data } of m.stream("x", { timeoutMs: 5 })) is<Same<typeof type, "stdout" | "stderr">>(), data.trim();
  await m.fork(["a", "b"] as const, { history: true });
  is<Same<Result["checkpoint"], number | undefined>>();
  // @ts-expect-error: a command is a string
  await m.exec(["ls"]);
  // @ts-expect-error: no such option
  await m.exec("ls", { timeout: 5 });
}
