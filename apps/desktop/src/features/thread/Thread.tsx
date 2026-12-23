import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { momentsOf } from "../../state/reduce";
import { setAutomatic, useSpeech } from "../../state/speech";
import { inspect, sendMessage, useLoki } from "../../state/store";
import { useTheme } from "../../lib/theme";
import { Icon } from "../../ui/Icon";
import { Sprite } from "../../ui/Sprite";
import { Composer } from "./Composer";
import { MomentRow } from "./MomentRow";

/** Leaving the end takes more than returning to it, so it never flickers. */
const LEAVE_PX = 80;
const RETURN_PX = 24;

/** The pretend model has a scripted answer for each of these. */
const REHEARSALS = ["你是誰？", "現在幾點？", "讀一個網頁", "假裝斷線"];

export function Thread() {
  const turns = useLoki((state) => state.turns);
  const openId = useLoki((state) => state.openId);
  const loaded = useLoki((state) => state.loaded);
  const character = useTheme((state) => state.character);
  const isScripted = useLoki((state) => state.status?.model_slot === "scripted");
  const moments = useMemo(() => momentsOf(turns), [turns]);

  const scroller = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  const [isAway, setAway] = useState(false);

  const follow = (behavior: ScrollBehavior) => {
    following.current = true;
    setAway(false);
    const element = scroller.current;
    element?.scrollTo({ top: element.scrollHeight, behavior });
  };

  const onScroll = () => {
    const element = scroller.current;
    if (!element) return;
    const distance = element.scrollHeight - element.scrollTop - element.clientHeight;
    if (distance > LEAVE_PX) following.current = false;
    if (distance < RETURN_PX) following.current = true;
    setAway(!following.current);
  };

  const newest = moments.at(-1)?.position;
  // Opening a conversation or sending a message always shows the end.
  // Runs on purpose when these change: these are the triggers
  useLayoutEffect(() => follow("instant"), [openId, loaded, newest]);
  // Runs on purpose when these change: every update may grow the page
  useLayoutEffect(() => {
    if (following.current) follow("instant");
  }, [turns]);

  if (!openId) return <main className="thread" />;

  return (
    <main className="thread">
      <Header newest={moments.at(-1)?.current.id ?? null} />
      <div className="thread-scroll" ref={scroller} onScroll={onScroll}>
        {loaded && moments.length === 0 ? (
          <div className="blank">
            <Sprite className="blank-mark" character={character} action="idle" height={208} />
            <h2 className="blank-title">時間線從這裡開始</h2>
            {isScripted && (
              <div className="blank-actions">
                {REHEARSALS.map((line) => (
                  <button
                    key={line}
                    type="button"
                    className="button"
                    onClick={() => void sendMessage(line)}
                  >
                    {line}
                  </button>
                ))}
              </div>
            )}
          </div>
        ) : (
          <ol className="thread-column">
            {moments.map((moment) => (
              <MomentRow
                key={moment.position}
                moment={moment}
                isLast={moment.position === newest}
              />
            ))}
          </ol>
        )}
      </div>
      <div className="composer-wrap">
        {isAway && (
          <button
            type="button"
            className="button button-small to-latest"
            onClick={() => follow("smooth")}
          >
            <Icon name="down" size={16} />
            最新訊息
          </button>
        )}
        <Composer key={openId} conversationId={openId} />
      </div>
    </main>
  );
}

function Header({ newest }: { newest: string | null }) {
  const title = useLoki(
    (state) => state.conversations.find(({ id }) => id === state.openId)?.title,
  );
  const inspecting = useLoki((state) => state.inspecting);
  const canSpeak = useLoki((state) => state.status?.can_speak === true);
  const isAutomatic = useSpeech((state) => state.automatic);
  return (
    <header className="thread-bar" data-tauri-drag-region>
      <h1 className="thread-title" data-tauri-drag-region>
        {title || "新對話"}
      </h1>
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
