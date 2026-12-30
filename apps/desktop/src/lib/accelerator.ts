/** Tauri accelerators, such as "Control+Alt+KeyO": key names are `event.code`. */
export const DEFAULT_SHORTCUT = "Control+Alt+KeyO";

export type Pressed = Pick<
  KeyboardEvent,
  "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey"
>;

const KEY =
  /^(Key[A-Z]|Digit\d|Space|Enter|Tab|Backspace|Delete|Insert|Home|End|PageUp|PageDown|Arrow(Up|Down|Left|Right)|Minus|Equal|Comma|Period|Slash|Backslash|Backquote|Semicolon|Quote|BracketLeft|BracketRight|F([1-9]|1\d|2[0-4]))$/;

/**
 * `null` while only modifiers are down, and without Ctrl, Alt or the system
 * key, which would take over ordinary typing.
 */
export function acceleratorFrom(event: Pressed, isMac: boolean): string | null {
  if (!KEY.test(event.code)) return null;
  if (!event.ctrlKey && !event.altKey && !event.metaKey) return null;
  return [
    event.ctrlKey && "Control",
    event.altKey && "Alt",
    event.shiftKey && "Shift",
    event.metaKey && (isMac ? "Command" : "Super"),
    event.code,
  ]
    .filter(Boolean)
    .join("+");
}

const MAC: Record<string, string> = {
  CommandOrControl: "⌘",
  Command: "⌘",
  Super: "⌘",
  Control: "⌃",
  Alt: "⌥",
  Shift: "⇧",
};
const OTHER: Record<string, string> = { CommandOrControl: "Ctrl", Control: "Ctrl", Super: "Win" };
const KEYS: Record<string, string> = {
  Space: "空白鍵",
  Minus: "-",
  Equal: "=",
  Comma: ",",
  Period: ".",
  Slash: "/",
  Backslash: "\\",
  Backquote: "`",
  Semicolon: ";",
  Quote: "'",
  BracketLeft: "[",
  BracketRight: "]",
  ArrowUp: "↑",
  ArrowDown: "↓",
  ArrowLeft: "←",
  ArrowRight: "→",
};

/** What is printed on each key. */
export function keycaps(accelerator: string, isMac: boolean): string[] {
  const modifiers = isMac ? MAC : OTHER;
  return accelerator
    .split("+")
    .filter(Boolean)
    .map((part) => modifiers[part] ?? KEYS[part] ?? part.replace(/^(Key|Digit)(?=.$)/, ""));
}

export const IS_MAC = /Mac/.test(navigator.userAgent);
