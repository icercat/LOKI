import { useEffect, useState } from "react";
import { Panel } from "./Panel";
import type { ComponentOf } from "./types";

const SHOWN_MS = 1_500;

/** Whichever of black and white reads better on a colour. */
const inkOn = (hex: string) => {
  const [r = 0, g = 0, b = 0] = [1, 3, 5]
    .map((from) => Number.parseInt(hex.slice(from, from + 2), 16) / 255)
    .map((part) => (part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.179 ? "#000000" : "#ffffff";
};

/** Colours side by side, as they will be used. A press copies one. */
export function Colors({ title, items }: ComponentOf<"colors">) {
  const [copied, setCopied] = useState<number | null>(null);
  useEffect(() => {
    if (copied === null) return;
    const timer = setTimeout(() => setCopied(null), SHOWN_MS);
    return () => clearTimeout(timer);
  }, [copied]);
  const copy = (hex: string, at: number) =>
    navigator.clipboard.writeText(hex).then(
      () => setCopied(at),
      () => setCopied(null),
    );
  return (
    <Panel kind="colors" title={title}>
      <ul className="palette">
        {items.map(({ hex, name }, at) => (
          <li key={at}>
            <button
              type="button"
              style={{ background: hex, color: inkOn(hex) }}
              aria-label={`複製 ${name ? `${name} ` : ""}${hex}`}
              onClick={() => void copy(hex, at)}
            >
              {name && <span>{name}</span>}
              <span className="palette-hex" aria-live="polite">
                {copied === at ? "已複製" : hex}
              </span>
            </button>
          </li>
        ))}
      </ul>
    </Panel>
  );
}
