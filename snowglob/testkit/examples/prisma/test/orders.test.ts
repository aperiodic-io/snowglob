import { expect, test } from "vitest";
import { prisma } from "../src/db.js";
import { order } from "../src/orders.js";

// These share the database of this file; other files have their own.
test("order", async () => {
  expect(await order(prisma, 10, 3)).toBe(7);
});

test("too much", async () => {
  await expect(order(prisma, 10, 100)).rejects.toThrow(/stock_not_negative/);
});
