import { test as base } from "snowglob-testkit/vitest";
import { expect } from "vitest";
import type { PrismaClient } from "../generated/client.js";
import { connect } from "../src/db.js";
import { order } from "../src/orders.js";

// A client on a database for each test. They can run at the same time and commit what they like.
const test = base.extend<{ prisma: PrismaClient }>({
  prisma: async ({ db }, use) => {
    const prisma = connect(db.url);
    await use(prisma);
    await prisma.$disconnect();
  },
});

test.concurrent("twenty customers at once", async ({ prisma, expect }) => {
  await Promise.all(Array.from({ length: 20 }, () => order(prisma, 1000, 1)));
  expect((await prisma.product.findUniqueOrThrow({ where: { id: 1000 } })).stock).toBe(980);
});

test.concurrent("sold out", async ({ prisma, expect }) => {
  await prisma.product.updateMany({ data: { stock: 0 } });
  await expect(order(prisma, 1000, 1)).rejects.toThrow();
});

test("the seed", async ({ prisma }) => {
  expect(await prisma.product.aggregate({ _count: true, _sum: { stock: true } })).toEqual({ _count: 1000, _sum: { stock: 500500 } });
});
