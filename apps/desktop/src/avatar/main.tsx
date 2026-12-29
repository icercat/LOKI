import { getCurrentWindow } from "@tauri-apps/api/window";
import "../styles/fonts";
import "../styles/tokens.css";
import "../styles/base.css";
import "../styles/controls.css";
import "../styles/avatar.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { followTheme } from "../lib/theme";
import { Avatar } from "./Avatar";
import { followPrivacy } from "../state/privacy";
import { useActivity, useAvatar, useWatch } from "./useActivity";

const studio = getCurrentWindow().label === "studio";
function Root() {
  const { activity, answer } = useActivity();
  const { size, roams, bounded, single_screen } = useAvatar();
  const watch = useWatch();
  return <Avatar studio={studio} activity={activity} height={studio ? 380 : size}
    roams={!studio && roams} bounded={bounded} singleScreen={single_screen} {...watch} onAnswer={answer} />;
}

void followPrivacy();
void followTheme().catch(console.error);

createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <Root />
  </StrictMode>,
);
