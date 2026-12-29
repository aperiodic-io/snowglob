// `setupFiles` for Vitest: a database for each test file, there before the file and what it imports are evaluated.
import { afterAll } from "vitest";
import { setenv, Testkit } from "./index.js";

const kit = await Testkit.open();
const fork = await kit.fork().catch(async (e) => {
  await kit.close();
  throw e;
});
const restore = setenv(fork.env);

afterAll(async () => {
  restore();
  await fork.drop();
  await kit.close();
});
