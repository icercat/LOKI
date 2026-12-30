import "./styles/fonts";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/controls.css";
import "./styles/surfaces.css";
import "./styles/app.css";
import "./styles/thread.css";
import "./styles/steps.css";
import "./styles/genui.css";
import "./styles/genui-photos.css";
import "./styles/genui-more.css";
import "./styles/genui-plan.css";
import "./styles/trace.css";
import "./styles/settings.css";
import "./styles/welcome.css";
import { followWake } from "./state/wake";
import { followRuntimeErrors } from "./state/diagnostics";
import { followPrivacy } from "./state/privacy";
import { resetAudiencePanel } from "./features/settings/AudienceSection";
import { UpdateNotice } from "./features/settings/UpdateSection";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { ObsFallback } from "./avatar/Obs";
import { followTheme } from "./lib/theme";
import { followGameMic } from "./state/gameMic";
import { followErrands } from "./state/errands";
import { followRemarks } from "./state/speech";
import { connect, refreshLibrary, start } from "./state/store";
import { isDesktop, type Session } from "./lib/platform";
import { listen } from "@tauri-apps/api/event";
import { UpdateActivity, isUpdateDesktop } from "./state/updateActivity";

const stopDiagnostics = followRuntimeErrors();
window.addEventListener("focus", refreshLibrary);
if (import.meta.hot) import.meta.hot.dispose(() => window.removeEventListener("focus", refreshLibrary));
if (import.meta.hot) import.meta.hot.dispose(stopDiagnostics);
if (isDesktop) {
  void followPrivacy();
  void resetAudiencePanel().catch(() => undefined);
  followWake();
  followGameMic();
  void listen<Session>("embedded-restarted", ({ payload }) => connect(payload)).catch(console.error);
}
void start();
void followTheme().catch(console.error);
void followRemarks().catch(console.error);
void followErrands().catch(console.error);

createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <UpdateActivity />
    <App />
    {isUpdateDesktop() && <UpdateNotice />}
    {isDesktop && <ObsFallback />}
  </StrictMode>,
);
