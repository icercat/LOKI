import "../styles/fonts";
import "../styles/tokens.css";
import "../styles/base.css";
import "../styles/controls.css";
import "../styles/surfaces.css";
import "../styles/thread.css";
import "../styles/steps.css";
import "../styles/genui.css";
import "../styles/genui-photos.css";
import "../styles/genui-more.css";
import "../styles/genui-plan.css";
import "../styles/quick.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { followTheme } from "../lib/theme";
import { onQuickHidden, onQuickShown } from "../lib/platform";
import { refreshSpeaker } from "../state/speech";
import { cancelListening } from "../state/hearing";
import { start } from "../state/store";
import { followUsage } from "../state/usage";
import { UpdateActivity } from "../state/updateActivity";
import { Quick } from "./Quick";
import { claimQuickHome, watchHost } from "./session";

claimQuickHome();
void start();
void refreshSpeaker();
void onQuickShown(() => void refreshSpeaker()).catch(console.error);
watchHost();
void onQuickHidden(cancelListening).catch(console.error);
void followTheme().catch(console.error);
void followUsage("quick").catch(console.error);

createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <UpdateActivity />
    <Quick />
  </StrictMode>,
);
