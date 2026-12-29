import type { TestAPI } from "vitest";
import type { Fork } from "./index.js";
/** Vitest's `test` with a database for each test that asks for `{ db }`. */
export const test: TestAPI<{ db: Fork }>;
export const it: typeof test;
