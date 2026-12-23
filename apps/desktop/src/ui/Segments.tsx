import { type CSSProperties, type KeyboardEvent, useRef } from "react";

interface Props<T extends string> {
  label: string;
  /** `tabs` switches what is shown; `radio` sets a value. */
  role: "tabs" | "radio";
  options: readonly { value: T; label: string }[];
  value: T;
  onChange(value: T): void;
}

const STEP: Record<string, number> = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 };

export function Segments<T extends string>({ label, role, options, value, onChange }: Props<T>) {
  const list = useRef<HTMLDivElement>(null);
  const isTabs = role === "tabs";
  const at = Math.max(0, options.findIndex((option) => option.value === value));

  const move = (event: KeyboardEvent) => {
    const step = STEP[event.key];
    if (!step) return;
    event.preventDefault();
    const next = (at + step + options.length) % options.length;
    const option = options[next];
    if (option) onChange(option.value);
    list.current?.querySelectorAll("button")[next]?.focus();
  };

  return (
    <div
      ref={list}
      className="segments"
      role={isTabs ? "tablist" : "radiogroup"}
      aria-label={label}
      style={{ "--at": at } as CSSProperties}
      onKeyDown={move}
    >
      {options.map((option, place) => {
        const selected = option.value === value;
        return (
          <button
            key={option.value}
            type="button"
            className="segment"
            style={{ gridColumn: place + 1 }}
            role={isTabs ? "tab" : "radio"}
            tabIndex={selected ? 0 : -1}
            onClick={() => onChange(option.value)}
            {...(isTabs ? { "aria-selected": selected } : { "aria-checked": selected })}
          >
            {option.label}
          </button>
        );
      })}
    </div>
  );
}
