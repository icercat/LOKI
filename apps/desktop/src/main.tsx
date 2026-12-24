import "./styles/fonts";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/controls.css";
import "./styles/surfaces.css";
import "./styles/app.css";
import "./styles/thread.css";
import "./styles/genui.css";
import "./styles/genui-photos.css";
import "./styles/genui-more.css";
import "./styles/genui-plan.css";
import "./styles/trace.css";
import "./styles/settings.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { followTheme } from "./lib/theme";
import { followRemarks } from "./state/speech";
import { start } from "./state/store";

void start();
void followTheme().catch(console.error);
void followRemarks().catch(console.error);

createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
