import dragon from "./forms/dragon.png";
import owl from "./forms/owl.png";
import rabbit from "./forms/rabbit.png";
import type { Form } from "./shapeShift";

// The native theme registry holds the full sheets for the desktop and OBS.
// These portraits let Settings show the choices without decoding all 192 frames.
export const formArt: Partial<Record<Form, string>> = { dragon, owl, rabbit };

export const dailyThemes = {
  rabbit: "frostey-rabbit",
  owl: "loki-night-owl",
  dragon: "loki-frostfire",
} as const;

export function dailyPortrait(id: string): string | undefined {
  const form = (Object.keys(dailyThemes) as (keyof typeof dailyThemes)[]).find(key => dailyThemes[key] === id);
  return form && formArt[form];
}
