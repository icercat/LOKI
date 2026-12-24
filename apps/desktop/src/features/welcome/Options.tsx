import { type KeyboardEvent, type ReactNode, useRef } from "react";

interface Props<T extends string> {
  label: string;
  options: readonly { value: T; name: string; note: string }[];
  value: T;
  onChange(value: T): void;
  /** Lies open below the chosen one. */
  children?: ReactNode;
}

const STEP: Record<string, number> = { ArrowUp: -1, ArrowLeft: -1, ArrowDown: 1, ArrowRight: 1 };

/** A choice of one, with a word on what each of them means. */
export function Options<T extends string>({ label, options, value, onChange, children }: Props<T>) {
  const list = useRef<HTMLDivElement>(null);
  const move = (event: KeyboardEvent) => {
    const step = STEP[event.key];
    const isOption = (event.target as Element).getAttribute("role") === "radio";
    if (!step || !isOption) return;
    event.preventDefault();
    const at = options.findIndex((option) => option.value === value);
    const next = (at + step + options.length) % options.length;
    const option = options[next];
    if (option) onChange(option.value);
    list.current?.querySelectorAll<HTMLElement>("[role=radio]")[next]?.focus();
  };
  return (
    <div className="options" ref={list} role="radiogroup" aria-label={label} onKeyDown={move}>
      {options.map((option) => {
        const isChosen = option.value === value;
        return (
          <div key={option.value} className="option">
            <button
              type="button"
              className="option-pick"
              role="radio"
              aria-checked={isChosen}
              aria-label={option.name}
              tabIndex={isChosen ? 0 : -1}
              onClick={() => onChange(option.value)}
            >
              <span className="option-mark" />
              <span className="option-name">{option.name}</span>
              <span className="option-note">{option.note}</span>
            </button>
            {isChosen && children && <div className="option-more">{children}</div>}
          </div>
        );
      })}
    </div>
  );
}
