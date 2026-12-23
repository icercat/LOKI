export type Trend = "up" | "down" | "flat";
export type Cell = string | number;

export interface Stat {
  label: string;
  value: string;
  change?: string;
  trend?: Trend;
}

export interface Fact {
  label: string;
  value: string;
}

export type FieldKind = "text" | "number" | "select" | "date" | "toggle" | "range";

export interface Field {
  id: string;
  label: string;
  kind: FieldKind;
  options: string[];
  min?: number;
  max?: number;
  value?: string;
}

export interface Point {
  label: string;
  value: number;
}

export type Component =
  | { type: "stats"; items: Stat[] }
  | { type: "table"; title?: string; columns: string[]; rows: Cell[][] }
  | { type: "chart"; kind: "bar" | "line"; title?: string; unit?: string; points: Point[] }
  | { type: "card"; title: string; text?: string; facts: Fact[] }
  | { type: "checklist"; title?: string; items: { text: string; done: boolean }[] }
  | { type: "timeline"; title?: string; items: { time: string; title: string; note?: string }[] }
  | { type: "choices"; prompt?: string; options: string[] }
  | { type: "form"; title?: string; fields: Field[]; submit?: string }
  | { type: "timer"; title?: string; seconds: number };

export type ComponentOf<T extends Component["type"]> = Extract<Component, { type: T }>;

export type Part =
  | { kind: "text"; text: string }
  | { kind: "ui"; components: Component[]; isOpen: boolean };
