import "../styles/fonts";
import "../styles/tokens.css";
import "../styles/base.css";
import "../styles/thread.css";
import "../styles/genui.css";
import "../styles/quick.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { followTheme } from "../lib/theme";
import { start } from "../state/store";
import { Quick } from "./Quick";
import { claimQuickHome, watchHost } from "./session";

claimQuickHome();
void start();
watchHost();
void followTheme().catch(console.error);

createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <Quick />
  </StrictMode>,
);
