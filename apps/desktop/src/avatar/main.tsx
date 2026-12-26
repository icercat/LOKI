import { getCurrentWindow } from "@tauri-apps/api/window";
import "../styles/fonts";
import "../styles/tokens.css";
import "../styles/base.css";
import "../styles/controls.css";
import "../styles/avatar.css";
import { StrictMode, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import {
  type Look,
  loadSettings,
  onLooked,
  onWatchChanged,
} from "../lib/platform";
import { followTheme } from "../lib/theme";
import { Avatar } from "./Avatar";
import { useActivity, useAvatar } from "./useActivity";

/** The eye shows for as long as the character may look at the screen. */
function useWatch(): { isWatching: boolean; look: Look | null } {
  const [isWatching, setWatching] = useState(false);
  const [look, setLook] = useState<Look | null>(null);
  useEffect(() => {
    void loadSettings().then(({ watch }) => setWatching(watch.enabled));
    const following = [
      onWatchChanged(({ enabled }) => {
        setWatching(enabled);
        if (!enabled) setLook(null);
      }),
      onLooked((next) => setLook(next.outcome.kind === "said" ? { ...next, picture: null } : null)),
    ];
    return () => {
      for (const each of following) void each.then((stop) => stop());
    };
  }, []);
  return { isWatching, look };
}

const studio = getCurrentWindow().label === "studio";
function Root() {
  const { activity, answer } = useActivity();
  const { size, roams, bounded } = useAvatar();
  const watch = useWatch();
  return <Avatar studio={studio} activity={activity} height={studio ? 380 : size} roams={!studio && roams} bounded={bounded} {...watch} onAnswer={answer} />;
}

void followTheme().catch(console.error);

createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <Root />
  </StrictMode>,
);
