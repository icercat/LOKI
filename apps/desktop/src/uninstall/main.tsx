import "../styles/fonts";
import "../styles/tokens.css";
import "../styles/base.css";
import "../styles/controls.css";
import "./uninstall.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { Uninstall } from "./Uninstall";

createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <Uninstall />
  </StrictMode>,
);
