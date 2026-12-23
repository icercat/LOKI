import type { ComponentProps, CSSProperties } from "react";

type Props = Omit<ComponentProps<"input">, "type" | "min" | "max" | "value"> & {
  min: number;
  max: number;
  value: number;
};

/** A range input whose track is filled up to its value. */
export function Slider({ min, max, value, ...rest }: Props) {
  const at = max > min ? (value - min) / (max - min) : 0;
  return (
    <input
      {...rest}
      type="range"
      className="slider"
      min={min}
      max={max}
      value={value}
      style={{ "--at": at } as CSSProperties}
    />
  );
}
