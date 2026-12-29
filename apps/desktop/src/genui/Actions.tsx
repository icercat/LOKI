// Components the reader can act on. Only the newest finished reply accepts
// input; an older one shows as settled.
import { type FormEvent, useId, useState } from "react";
import { Icon } from "../ui/Icon";
import { Slider } from "../ui/Slider";
import { useEditor } from "./kept";
import { Part } from "./Part";
import type { ComponentOf, Field } from "./types";

export interface Acting {
  isLive: boolean;
  /** Sends a message as the reader. Resolves to false when it was not taken. */
  onSend(text: string): Promise<boolean>;
}

export function Checklist({ title, items, isLive }: ComponentOf<"checklist"> & Acting) {
  /** Only what the reader ticked here; the rest follows the reply. */
  const [ticked, setTicked] = useState<Readonly<Record<number, boolean>>>({});
  const isDone = (place: number) => ticked[place] ?? items[place]?.done === true;
  const count = items.filter((_, place) => isDone(place)).length;
  return (
    <Part
      kind="checklist"
      title={title}
      aside={<span className="part-aside">{`${count} / ${items.length}`}</span>}
    >
      <ul className="ticks">
        {items.map((item, place) => (
          <li key={place}>
            <button
              type="button"
              className="tick"
              role="checkbox"
              aria-checked={isDone(place)}
              disabled={!isLive}
              onClick={() => setTicked((known) => ({ ...known, [place]: !isDone(place) }))}
            >
              <span className="tick-box">
                <Icon name="check" size={13} />
              </span>
              <span className="tick-text">{item.text}</span>
            </button>
          </li>
        ))}
      </ul>
    </Part>
  );
}

export function Choices({ prompt, options, isLive, onSend }: ComponentOf<"choices"> & Acting) {
  const [picked, setPicked] = useState<string | null>(null);
  const pick = async (option: string) => {
    setPicked(option);
    if (!(await onSend(option))) setPicked(null);
  };
  return (
    <div className="choices" role="group" aria-label={prompt ?? "選項"}>
      {prompt && <p className="choices-prompt">{prompt}</p>}
      <div className="choices-row">
        {options.map((option) => (
          <button
            key={option}
            type="button"
            className="choice"
            aria-pressed={picked === option}
            disabled={!isLive || picked !== null}
            onClick={() => void pick(option)}
          >
            {option}
          </button>
        ))}
      </div>
    </div>
  );
}

/** A map, because the model picks the ids: "constructor" is as good as any. */
type Values = ReadonlyMap<string, string>;
const UNCHANGED: Values = new Map();

const startOf = ({ kind, value, min, max, options }: Field): string => {
  if (kind === "toggle") return value === "true" || value === "是" ? "是" : "否";
  if (kind === "range") {
    const given = Number.parseFloat(value ?? "");
    const [low, high] = [min ?? 0, max ?? 100];
    return String(Math.min(high, Math.max(low, Number.isFinite(given) ? given : low)));
  }
  if (kind === "select") return value && options.includes(value) ? value : (options[0] ?? "");
  return value ?? "";
};

export function Form({ id, title, fields, submit, isLive, onSend }: ComponentOf<"form"> & Acting & { id: string }) {
  const { value: edited, edit, discard, send, sending, sent, dirty } = useEditor<Values>(`${id}/form`, UNCHANGED);
  const change = (field: Field, value: string) => {
    const next = new Map(edited);
    if (value === startOf(field)) next.delete(field.id);
    else next.set(field.id, value);
    edit(next.size ? next : UNCHANGED);
  };
  const valueOf = (field: Field) => edited.get(field.id) ?? startOf(field);
  const lines = fields
    .filter((field) => valueOf(field).trim())
    .map((field) => `${field.label}：${valueOf(field).trim()}`);
  const isOpen = isLive && !sending && sent === null;
  const label = submit ?? "送出";

  const submitForm = (event: FormEvent) => {
    event.preventDefault();
    if (!isOpen || !lines.length) return;
    void send(label, () => onSend(lines.join("\n")));
  };

  const foot = (
    <div className="form-foot">
      {dirty && (
        <button type="button" className="button" disabled={sending} onClick={discard}>
          放棄修改
        </button>
      )}
      {sent !== null && (
        <span className="form-sent">
          <Icon name="check" size={15} />
          已送出
        </span>
      )}
      <button type="submit" className="button button-key" disabled={!isOpen || !lines.length}>
        {sending ? "送出中…" : label}
      </button>
    </div>
  );

  return (
    <form data-update-dirty={dirty || sending} onSubmit={submitForm}>
      <Part kind="form" title={title}>
        <fieldset disabled={!isOpen}>
          {fields.map((field) => (
            <FormField
              key={field.id}
              field={field}
              value={valueOf(field)}
              onChange={(value) => change(field, value)}
            />
          ))}
        </fieldset>
        {foot}
      </Part>
    </form>
  );
}

interface FieldProps {
  field: Field;
  value: string;
  onChange(value: string): void;
}

function FormField({ field, value, onChange }: FieldProps) {
  const id = useId();
  const { label, kind } = field;
  if (kind === "toggle") {
    return (
      <div className="form-row">
        <span id={id}>{label}</span>
        <button
          type="button"
          className="switch"
          role="switch"
          aria-labelledby={id}
          aria-checked={value === "是"}
          onClick={() => onChange(value === "是" ? "否" : "是")}
        />
      </div>
    );
  }
  const shared = {
    id,
    value,
    onChange: (event: { target: { value: string } }) => onChange(event.target.value),
  };
  return (
    <div className="form-row">
      <label htmlFor={id}>{label}</label>
      {kind === "select" ? (
        <select className="input" {...shared}>
          {field.options.map((option) => (
            <option key={option}>{option}</option>
          ))}
        </select>
      ) : kind === "range" ? (
        <span className="form-range">
          <Slider
            id={id}
            min={field.min ?? 0}
            max={field.max ?? 100}
            value={Number(value)}
            onChange={shared.onChange}
          />
          <output htmlFor={id}>{value}</output>
        </span>
      ) : (
        <input type={kind} className="input" min={field.min} max={field.max} {...shared} />
      )}
    </div>
  );
}
