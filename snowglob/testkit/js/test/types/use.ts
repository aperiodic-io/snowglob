import { Testkit, useFork } from "snowglob-testkit";
import { test } from "snowglob-testkit/vitest";
import setup from "snowglob-testkit/setup";
import teardown from "snowglob-testkit/teardown";
import Env, { withFork } from "snowglob-testkit/jest";
const kit = await Testkit.open({ seed: "x", inputs: ["y"] });
{ await using f = await kit.fork({ keep: true }); const s: string = f.url + f.env["A"]; s; }
test("x", async ({ db }) => { const p: number = db.port; p; });
const db = useFork(); db.url; setup; teardown; Env; withFork(Env);
// @ts-expect-error
await kit.fork({ kep: 1 });
