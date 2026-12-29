import { discount, format } from "../src/price";

const rates = [{ from: 10, percent: 5 }, { from: 100, percent: 12 }];
test.each([[1, 0], [10, 5], [99, 5], [100, 12], [5000, 12]])("discount for %i units", (u, d) => expect(discount(u, rates)).toBe(d));
test.each([[5, "0.05"], [123456, "1,234.56"], [-100, "-1.00"]])("format %i", (c, s) => expect(format(c)).toBe(s));
