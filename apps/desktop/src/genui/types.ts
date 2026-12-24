export type Trend = "up" | "down" | "flat";
export type Cell = string | number;

export interface Stat {
  label: string;
  value: string;
  change?: string;
  trend?: Trend;
  /** The way it went, oldest first. */
  points: number[];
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

export interface Photo {
  /** Named by a tool. The host decides whether it may be shown. */
  src: string;
  caption?: string;
}

export interface Offer {
  name: string;
  price?: string;
  text?: string;
  src?: string;
  good: string[];
  bad: string[];
  pick: boolean;
}

export interface Found {
  title: string;
  /** Checked to be a web address. */
  url?: string;
  /** Where it is from, when that is not a web page. */
  source?: string;
  date?: string;
  text?: string;
  src?: string;
}

export interface Step {
  title: string;
  text?: string;
  seconds?: number;
}

export type Sky = "sun" | "partly" | "cloud" | "rain" | "storm" | "snow" | "fog";

export interface Day {
  label: string;
  low: number;
  high: number;
  sky: Sky;
  /** Chance of rain in percent. */
  rain?: number;
}

export interface Goal {
  label: string;
  value: number;
  max: number;
  unit?: string;
}

export type Mode = "walk" | "train" | "bus" | "flight" | "car" | "boat" | "bike";

export interface Leg {
  mode: Mode;
  name?: string;
  from: string;
  to: string;
  start?: string;
  end?: string;
  duration?: string;
  note?: string;
}

export interface Mark {
  /** As 2027-03-26, checked to exist. */
  date: string;
  end: string;
  label: string;
}

export interface Question {
  prompt: string;
  options: string[];
  answer: string;
  why?: string;
}

export interface Colour {
  name?: string;
  hex: string;
}

export type Component =
  | { type: "stats"; items: Stat[] }
  | { type: "table"; title?: string; columns: string[]; rows: Cell[][] }
  | {
      type: "chart";
      kind: "bar" | "line" | "share";
      title?: string;
      unit?: string;
      points: Point[];
    }
  | { type: "card"; title: string; text?: string; facts: Fact[] }
  | { type: "checklist"; title?: string; items: { text: string; done: boolean }[] }
  | { type: "timeline"; title?: string; items: { time: string; title: string; note?: string }[] }
  | { type: "choices"; prompt?: string; options: string[] }
  | { type: "form"; title?: string; fields: Field[]; submit?: string }
  | { type: "timer"; title?: string; seconds: number }
  | { type: "photos"; title?: string; layout: "stack" | "grid"; items: Photo[] }
  | { type: "compare"; title?: string; items: Offer[] }
  | { type: "results"; title?: string; items: Found[] }
  | { type: "steps"; title?: string; items: Step[] }
  | { type: "draft"; to?: string; subject?: string; text: string; options: string[] }
  | { type: "weather"; place?: string; now?: number; sky: Sky; text?: string; days: Day[] }
  | { type: "progress"; title?: string; items: Goal[] }
  | { type: "route"; title?: string; legs: Leg[] }
  | { type: "calendar"; title?: string; month: string; days: Mark[]; pick: boolean }
  | { type: "quiz"; title?: string; items: Question[] }
  | { type: "colors"; title?: string; items: Colour[] };

export type ComponentOf<T extends Component["type"]> = Extract<Component, { type: T }>;

export type Part =
  | { kind: "text"; text: string }
  | { kind: "ui"; components: Component[]; isOpen: boolean };
