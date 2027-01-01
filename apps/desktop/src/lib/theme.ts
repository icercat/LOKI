import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { create } from "zustand";
import loki from "../../src-tauri/themes/loki/theme.json";
import lokiSheet from "../../src-tauri/themes/loki/sheet-complete.png";
import { isDesktop, type Session } from "./platform";

export interface Palette {
  accent: string;
  ground: string;
  ink: string;
}

export interface Colors {
  light: Palette;
  dark: Palette;
}

export interface Action {
  row: number;
  frames: number;
  fps: number;
  loop: boolean;
}

export interface Character {
  frame: { width: number; height: number };
  actions: { [name: string]: Action | undefined };
  /** Something an `<img>` can show. */
  source: string;
}

export interface Theme {
  id: string;
  built_in: boolean;
  name: string;
  appearance: string;
  /** How it sounds, in words. */
  voice: string;
  colors: Colors;
  /** `null` uses personality.md in the data folder. */
  personality: string | null;
  avatar_prompt: string;
}

export interface ThemeDraft {
  id: string | null;
  name: string;
  appearance: string;
  voice: string;
  personality: string;
  colors: Colors;
}

const BUILT_IN: Theme = { ...loki, id: "loki", built_in: true, personality: null, avatar_prompt: "" };
const LOKI: Character = { ...loki.avatar, source: lokiSheet };

export const useTheme = create<{ theme: Theme; character: Character }>(() => ({
  theme: BUILT_IN,
  character: LOKI,
}));

export const listThemes = () => invoke<Theme[]>("themes");
export const loadCharacter = (id: string) => invoke<Character>("theme_avatar", { id });
export const chooseTheme = (id: string) => invoke<Session>("use_theme", { id });
export const saveTheme = (draft: ThemeDraft) => invoke<Theme>("save_theme", { draft });
export const deleteTheme = (id: string) => invoke<Session>("delete_theme", { id });
export const importSheet = (id: string, picture: ArrayBuffer) =>
  invoke<Theme>("import_sheet", picture, { headers: { theme: id } });

const HEX = /^#[0-9a-f]{6}$/i;

const PAPER = "#ffffff";
const BLACK = "#0b0d10";

/** Ink or white, whichever reads better on the accent. */
const onAccent = (accent: string) =>
  contrast(accent, BLACK) >= contrast(accent, PAPER) ? BLACK : PAPER;

const variables = ({ accent, ground, ink }: Palette) =>
  [accent, ground, ink].every((color) => HEX.test(color))
    ? `--accent:${accent};--on-accent:${onAccent(accent)};--ground:${ground};--ink:${ink}`
    : "";

/**
 * The rest of the palette is mixed from these three in tokens.css. A page may
 * force a scheme with `data-theme`; otherwise the system decides.
 */
export function themeCss({ light, dark }: Colors): string {
  const day = variables(light);
  const night = variables(dark);
  const forced = night
    ? `@media(prefers-color-scheme:dark){:root:not([data-theme="light"]){${night}}}:root[data-theme="dark"]{${night}}`
    : "";
  return `${day ? `:root{${day}}` : ""}${forced}`;
}

let styles: HTMLStyleElement | null = null;

function paint(colors: Colors): void {
  if (!styles) {
    styles = document.createElement("style");
    document.head.append(styles);
  }
  styles.textContent = themeCss(colors);
}

let revision = 0;

async function refresh(): Promise<void> {
  const request = ++revision;
  const theme = await invoke<Theme>("theme");
  const character = await loadCharacter(theme.id).catch(() => LOKI);
  if (request !== revision) return;
  paint(theme.colors);
  useTheme.setState({ theme, character });
}

/** Loads the chosen theme and keeps up with changes made in any window. */
export async function followTheme(): Promise<void> {
  if (!isDesktop) return;
  await listen("theme-changed", () => void refresh().catch(console.error));
  await refresh();
}

function luminance(color: string): number {
  const [r = 0, g = 0, b = 0] = [1, 3, 5].map((at) => {
    const part = Number.parseInt(color.slice(at, at + 2), 16) / 255;
    return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG contrast, from 1 to 21. */
export function contrast(one: string, other: string): number {
  const [dark = 0, light = 0] = [luminance(one), luminance(other)].sort((a, b) => a - b);
  return (light + 0.05) / (dark + 0.05);
}
