import { best, parse, total, Order } from "../src/order";

const many: Order[] = Array.from({ length: 3000 }, (_, i) => ({ id: i, customer: `c${i % 37}`, lines: [{ sku: "a", units: 1 + (i % 5), cents: 100 + i }] }));

test("total adds units times cents", () => expect(total(many[4])).toBe(5 * 104));
test("parse accepts what it wrote", () => expect(parse(JSON.stringify(many))).toEqual(many));
test("parse rejects an order without lines", () => expect(() => parse('[{"id":1,"customer":"x","lines":[]}]')).toThrow());
test.each([1, 3, 10])("best %i", (n) => expect(best(many, n)).toHaveLength(n));
