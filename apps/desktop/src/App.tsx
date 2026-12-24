import { useEffect } from "react";
import { Settings } from "./features/settings/Settings";
import { Sidebar } from "./features/sidebar/Sidebar";
import { Thread } from "./features/thread/Thread";
import { TraceSheet } from "./features/trace/TraceSheet";
import { Welcome } from "./features/welcome/Welcome";
import { explainRefusal } from "./lib/explain";
import { isDesktop, onOpenConversation, openDataFolder } from "./lib/platform";
import { useTheme } from "./lib/theme";
import {
  dismissNotice,
  inspect,
  newConversation,
  openConversation,
  openSettings,
  start,
  useLoki,
} from "./state/store";
import { useNotice } from "./state/notice";
import { useWelcoming } from "./state/welcome";
import { Icon } from "./ui/Icon";
import { Sprite } from "./ui/Sprite";
import { useNoStrayDrops } from "./ui/useDrop";

export function App() {
  const session = useLoki((state) => state.session);
  const refusal = useLoki((state) => (state.link === "refused" ? state.refusal : null));
  const hasSheet = useLoki(
    (state) => state.inspecting !== null && state.turns.some(({ id }) => id === state.inspecting),
  );
  const settingsOpen = useLoki((state) => state.settingsOpen);
  useShortcuts();
  useAvatarRequests();
  useNoStrayDrops();
  const isWelcoming = useWelcoming();

  if (!session) return null;
  if (isWelcoming) {
    return (
      <>
        <Welcome />
        <Notice />
      </>
    );
  }
  const isBlocked = session.error !== null || refusal !== null;

  return (
    <>
      <div className={`app ${hasSheet && !isBlocked ? "has-sheet" : ""}`}>
        <Sidebar />
        {isBlocked ? <Blocked error={session.error} refusal={refusal} /> : <Thread />}
        {hasSheet && !isBlocked && <TraceSheet />}
      </div>
      {settingsOpen && <Settings />}
      <Notice />
    </>
  );
}

function Blocked({ error, refusal }: { error: string | null; refusal: string | null }) {
  const character = useTheme((state) => state.character);
  const isUnset = error === "not_configured";
  const { title, fix } = isUnset
    ? { title: "尚未連到主機", fix: "" }
    : error
      ? { title: "Loki 無法啟動", fix: error }
      : explainRefusal(refusal ?? "");
  return (
    <main className="thread">
      <div className="thread-drag" data-tauri-drag-region />
      <div className="blank" role="alert">
        <Sprite className="blank-mark" character={character} action="sad" height={150} />
        <h1 className="blank-title">{title}</h1>
        {fix && <p className="blank-text">{fix}</p>}
        <div className="blank-actions">
          {isDesktop && error && (
            <button type="button" className="button" onClick={() => void openDataFolder()}>
              開啟設定檔資料夾
            </button>
          )}
          {!isUnset && (
            <button type="button" className="button" onClick={() => void start()}>
              再試一次
            </button>
          )}
          <button type="button" className="button button-key" onClick={() => openSettings(true)}>
            設定
          </button>
        </div>
      </div>
    </main>
  );
}

function Notice() {
  const notice = useNotice();

  return (
    <div role="status">
      {notice && (
        <div className="notice">
          {notice}
          <button
            type="button"
            className="icon-button"
            aria-label="關閉通知"
            onClick={dismissNotice}
          >
            <Icon name="close" size={16} />
          </button>
        </div>
      )}
    </div>
  );
}

/** A click on the character's bubble opens the conversation it was talking about. */
function useAvatarRequests(): void {
  useEffect(() => {
    if (!isDesktop) return;
    const listening = onOpenConversation((id) => {
      if (id) void openConversation(id);
    });
    return () => void listening.then((stop) => stop());
  }, []);
}

function useShortcuts(): void {
  useEffect(() => {
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.altKey || event.shiftKey) return;
      const state = useLoki.getState();
      const actions: { [key: string]: () => void } = {
        n: () => void newConversation(),
        i: () => void inspect(state.inspecting ? null : (state.turns.at(-1)?.id ?? null)),
        ",": () => openSettings(!state.settingsOpen),
      };
      const action = actions[event.key];
      if (!action) return;
      event.preventDefault();
      action();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
}
