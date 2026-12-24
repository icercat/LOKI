interface Props {
  /** What is measured, for a screen reader. */
  label: string;
  value: number;
  max: number;
  /** The amount in words. */
  text: string;
  isTight?: boolean;
}

/** How much of something there is, as a thin line. */
export function Meter({ label, value, max, text, isTight = false }: Props) {
  const share = max > 0 ? Math.min(1, Math.max(0, value / max)) : 0;
  return (
    <span
      className={`meter ${isTight ? "is-tight" : ""}`}
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={max}
      aria-valuenow={Math.min(value, max)}
      aria-valuetext={text}
    >
      <span style={{ transform: `translateX(${(share - 1) * 100}%)` }} />
    </span>
  );
}
