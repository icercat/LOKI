import dragon from "./forms/dragon.png";
import owl from "./forms/owl.png";
import rabbit from "./forms/rabbit.png";
import dragonSheet from "./forms/dragon-sheet.png";
import owlSheet from "./forms/owl-sheet.png";
import rabbitSheet from "./forms/rabbit-sheet.png";
import type { Form } from "./shapeShift";

// Keep the small settings portraits separate so opening Settings never
// decodes three 1536 × 6560 sheets. Only the active disguise loads a sheet.
export const formArt: Partial<Record<Form, string>> = { dragon, owl, rabbit };

export const formSheets: Partial<Record<Form, string>> = {
  dragon: dragonSheet, owl: owlSheet, rabbit: rabbitSheet,
};
