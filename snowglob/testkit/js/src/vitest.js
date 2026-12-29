// `test` with a database for each test that asks for one: test("...", async ({ db }) => { db.url }).
import { afterAll, test as base } from "vitest";
import { Testkit } from "./index.js";

let kit;
afterAll(async () => {
  await (await kit?.catch(() => undefined))?.close();
  kit = undefined;
});

export const test = base.extend({
  // Vitest reads the braces: a fixture without needs must say so.
  db: async ({}, use) => {
    const fork = await (await (kit ??= Testkit.open())).fork();
    try {
      await use(fork);
    } finally {
      await fork.drop();
    }
  },
});
export const it = test;
