export function seconds(ms: number): string {
  return `${(Math.max(0, ms) / 1000).toFixed(2)} 秒`;
}

const count = new Intl.NumberFormat("zh-TW");
export const number = (value: number) => count.format(value);

const DAY = 86_400_000;

export type DayGroup = "今天" | "昨天" | "本週" | "更早";

export function dayGroup(time: number, now: number): DayGroup {
  const midnight = new Date(now).setHours(0, 0, 0, 0);
  if (time >= midnight) return "今天";
  if (time >= midnight - DAY) return "昨天";
  if (time >= midnight - 6 * DAY) return "本週";
  return "更早";
}

export function clock(time: number): string {
  return new Date(time).toLocaleString("zh-TW", {
    month: "numeric",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}
