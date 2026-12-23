/** Round steps covering `values` and zero, for a chart's value axis. */
export function ticksFor(values: readonly number[], wanted = 4): number[] {
  const low = Math.min(0, ...values);
  const high = Math.max(0, ...values);
  const span = high - low || 1;
  const rough = span / wanted;
  const power = 10 ** Math.floor(Math.log10(rough));
  const step = power * ([1, 2, 2.5, 5, 10].find((each) => each * power >= rough) ?? 10);
  const first = Math.floor(low / step);
  const last = Math.max(Math.ceil(high / step), first + 1);
  // Multiplying a whole count keeps 0.1 + 0.2 out of the labels.
  return Array.from({ length: last - first + 1 }, (_, at) =>
    Number(((first + at) * step).toPrecision(12)),
  );
}

const SHORT = new Intl.NumberFormat("zh-TW", { notation: "compact", maximumFractionDigits: 1 });
const LONG = new Intl.NumberFormat("zh-TW", { maximumFractionDigits: 2 });

export const axisLabel = (value: number) =>
  Math.abs(value) >= 10_000 ? SHORT.format(value) : LONG.format(value);
export const valueLabel = (value: number) => LONG.format(value);
