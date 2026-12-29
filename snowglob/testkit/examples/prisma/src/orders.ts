import type { PrismaClient } from "../generated/client.js";

/** Take n pieces out of stock; returns what is left. */
export async function order(db: PrismaClient, product: number, n: number): Promise<number> {
  const p = await db.product.update({ where: { id: product }, data: { stock: { decrement: n } } });
  return p.stock;
}
