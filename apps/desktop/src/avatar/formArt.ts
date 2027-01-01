import dragon from "./forms/dragon.png";
import owl from "./forms/owl.png";
import rabbit from "./forms/rabbit.png";
import type { Form } from "./shapeShift";

// Imported URLs resolve inside the installed desktop, including offline.
// The original three forms continue to use the built-in animation sheets.
export const formArt: Partial<Record<Form, string>> = { dragon, owl, rabbit };
