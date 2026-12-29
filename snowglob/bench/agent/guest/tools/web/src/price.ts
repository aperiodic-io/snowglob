export type Rate = { from: number; percent: number };

/** The discount in percent for so many units: the last step that has been reached. */
export function discount(units: number, rates: readonly Rate[]): number {
  let r = 0;
  for (const x of rates) if (units > x.from) r = x.percent;
  return r;
}
export function format(cents: number): string {
  const s = Math.abs(cents).toString().padStart(3, "0");
  return `${cents < 0 ? "-" : ""}${s.slice(0, -2).replace(/\B(?=(\d{3})+$)/g, ",")}.${s.slice(-2)}`;
}
