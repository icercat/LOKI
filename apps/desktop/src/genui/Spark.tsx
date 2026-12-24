const WIDTH = 96;
const HEIGHT = 26;
const INSET = 3;

/** How a figure got to where it is. The words beside it say the same. */
export function Spark({ points }: { points: number[] }) {
  const [low, high] = [Math.min(...points), Math.max(...points)];
  const x = (place: number) => INSET + (place / (points.length - 1)) * (WIDTH - INSET * 2);
  const y = (value: number) =>
    high === low
      ? HEIGHT / 2
      : INSET + ((high - value) / (high - low)) * (HEIGHT - INSET * 2);
  const last = points.length - 1;
  return (
    <dd className="spark" aria-hidden="true">
      <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} width={WIDTH} height={HEIGHT}>
        <path d={points.map((value, at) => `${at ? "L" : "M"}${x(at)} ${y(value)}`).join("")} />
        <circle cx={x(last)} cy={y(points[last] ?? 0)} r={2.75} />
      </svg>
    </dd>
  );
}
