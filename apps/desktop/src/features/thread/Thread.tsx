import { useEffect, useMemo, useState } from "react";
import { ConversationTitle } from "../ConversationTitle";
import { isDesktop, loadSettings } from "../../lib/platform";
import { attach } from "../../state/attachments";
import { momentsOf } from "../../state/reduce";
import { setAutomatic, useSpeech } from "../../state/speech";
import { inspect, sendMessage, useLoki } from "../../state/store";
import { useWelcome } from "../../state/welcome";
import { useTheme } from "../../lib/theme";
import { Icon } from "../../ui/Icon";
import { Keys } from "../../ui/Keys";
import { Sprite } from "../../ui/Sprite";
import { useDrop } from "../../ui/useDrop";
import { ToolStatus } from "./Answer";
import { Composer } from "./Composer";
import { LetGo } from "./following";
import { MomentRow } from "./MomentRow";
import { Trust } from "./Trust";
import { useFollow } from "./useFollow";
import { useTurnActivity } from "./useTurnActivity";

/** The pretend model has a scripted answer for each of these. */
const REHEARSALS = ["你是誰？", "現在幾點？", "讀一個網頁", "假裝斷線"];
/** For somebody who was just shown around. */
const FIRST_LINES = ["你能幫我做什麼？", "規劃三天兩夜的京都之旅", "這個週末台北會下雨嗎？"];

export function Thread() {
  const turns = useLoki((state) => state.turns);
  const openId = useLoki((state) => state.openId);
  const loaded = useLoki((state) => state.loaded);
  const isScripted = useLoki((state) => state.status?.model_slot === "scripted");
  const moments = useMemo(() => momentsOf(turns), [turns]);
  const { turnId, mood, tool } = useTurnActivity(turns);

  const newest = moments.at(-1)?.position;
  const { scroller, onScroll, isAway, toEnd, letGo } = useFollow([openId, loaded, newest], turns);
  const drop = useDrop((files) => {
    if (openId) void attach(openId, files);
  });

  if (!openId) return <main className="thread" />;

  const isEmpty = loaded && moments.length === 0;

  return (
    <main className={drop.isOver ? "thread is-catching" : "thread"} {...drop.target}>
      <Header newest={moments.at(-1)?.current.id ?? null} />
      <div className="thread-scroll" ref={scroller} onScroll={onScroll}>
        {isEmpty ? (
          <Start isScripted={isScripted} openId={openId} />
        ) : (
          <LetGo value={letGo}>
            <ol className="thread-column">
              {moments.map((moment) => (
                <MomentRow
                  key={moment.position}
                  moment={moment}
                  isLast={moment.position === newest}
                  mood={moment.current.id === turnId ? mood : undefined}
                />
              ))}
            </ol>
          </LetGo>
        )}
      </div>
      <div className="composer-wrap">
        {isAway && (
          <button
            type="button"
            className="button button-small to-latest"
            onClick={toEnd}
          >
            <Icon name="down" size={16} />
            最新訊息
          </button>
        )}
        <ToolStatus tool={tool} />
        <Composer key={openId} conversationId={openId} isCatching={drop.isOver} />
      </div>
    </main>
  );
}

/** The keys for the quick window, where there is one. */
function useShortcutKeys(): string {
  const [shortcut, setShortcut] = useState("");
  useEffect(() => {
    if (isDesktop) void loadSettings().then(
      (values) => setShortcut(values.shortcut_problem ? "" : values.shortcut),
      () => undefined,
    );
  }, []);
  return shortcut;
}

/** A conversation with nothing in it: the character waits on the composer. */
function Start({ isScripted, openId }: { isScripted: boolean; openId: string }) {
  const character = useTheme((state) => state.character);
  const shortcut = useShortcutKeys();
  const isNew = useWelcome(({ startedIn }) => startedIn !== null && startedIn === openId);
  const lines = isScripted ? REHEARSALS : isNew ? FIRST_LINES : [];
  return (
    <div className="start">
      <Sprite className="start-mark" character={character} action="idle" height={132} />
      <h2 className="start-title">想聊什麼</h2>
      {shortcut && (
        <p className="start-hint">
          在其他程式裡按 <Keys shortcut={shortcut} /> 快速問
        </p>
      )}
      {lines.length > 0 && (
        <div className="choices-row start-lines">
          {lines.map((line) => (
            <button key={line} type="button" className="choice" onClick={() => void sendMessage(line)}>
              {line}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

function Header({ newest }: { newest: string | null }) {
  const item = useLoki(
    (state) => state.conversations.find(({ id }) => id === state.openId),
  );
  const inspecting = useLoki((state) => state.inspecting);
  const canSpeak = useSpeech((state) => state.canSpeak);
  const isAutomatic = useSpeech((state) => state.automatic);
  return (
    <header className="thread-bar" data-tauri-drag-region>
      <h1 className="thread-title" data-tauri-drag-region>
        <ConversationTitle item={item} />
      </h1>
      <Trust />
      {canSpeak && (
        <button
          type="button"
          className="icon-button"
          aria-label="自動朗讀"
          title="自動朗讀"
          aria-pressed={isAutomatic}
          onClick={() => setAutomatic(!isAutomatic)}
        >
          <Icon name="voice" />
        </button>
      )}
      {newest && (
        <button
          type="button"
          className="icon-button"
          aria-label="過程"
          title="過程"
          aria-pressed={inspecting !== null}
          onClick={() => void inspect(inspecting ? null : newest)}
        >
          <Icon name="trace" />
        </button>
      )}
    </header>
  );
}
