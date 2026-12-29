// `globalSetup` for Vitest and Jest: builds the seed once, before there are workers, and tidies up after them.
import { NOWHERE, setenv, Testkit } from "./index.js";

let kit;

export async function setup() {
  kit = await Testkit.open();
  try {
    await kit.reap();
    await kit.seed();
  } catch (e) {
    await kit.close();
    throw e;
  }
  setenv(Object.fromEntries(kit.config.env.map((name) => [name, NOWHERE]))); // workers inherit it
}

export async function teardown() {
  await kit?.reap(); // what crashed workers left
  await kit?.close();
}

/** Vitest takes a returned function as the teardown. Jest ignores it and has `globalTeardown`. */
export default async function () {
  await setup();
  globalThis.__snowglobTestkitTeardown = teardown;
  return teardown;
}
