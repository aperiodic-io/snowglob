import { z } from "zod";
import _ from "lodash";

export const Line = z.object({ sku: z.string().min(1), units: z.number().int().positive(), cents: z.number().int().nonnegative() });
export const Order = z.object({ id: z.number().int(), customer: z.string(), lines: z.array(Line).min(1), note: z.string().optional() });
export type Order = z.infer<typeof Order>;

export function total(o: Order): number {
  return _.sumBy(o.lines, (l) => l.units * l.cents);
}
export function parse(text: string): Order[] {
  return z.array(Order).parse(JSON.parse(text));
}
export function best(orders: Order[], n: number): string[] {
  const by = _.groupBy(orders, "customer");
  return _.take(_.orderBy(Object.keys(by), [(c) => _.sumBy(by[c], total), _.identity], ["desc", "asc"]), n);
}
