import { getCurrentWindow } from "@tauri-apps/api/window";
import { type PointerEvent, useEffect, useRef, useState } from "react";
import { COMMAND, dreamWords, explainTool, SCREEN, TURN_ERRORS } from "../lib/explain";
import { nameOf } from "../lib/files";
import { type Look, openMain, showAvatarBubble, showAvatarMenu } from "../lib/platform";
import { useTheme } from "../lib/theme";
import { isFinished } from "../state/reduce";
import { Icon } from "../ui/Icon";
import { Sprite } from "../ui/Sprite";
import { type Activity, lastWords, mood } from "./activity";
import { useStroll } from "./useStroll";

/** How long the last words stay up. */
const LINGER_MS = 9_000;
const DRAG_PX = 4;

interface Props {
  activity: Activity;
  height: number;
  /** Whether it may walk about. */
  roams: boolean;
  isWatching: boolean;
  /** The last glance at the screen that led to a remark. */
  look: Look | null;
  onAnswer(allow: boolean): Promise<void>;
}

export function Avatar({ activity, height, roams, isWatching, look, onAnswer }: Props) {
  const { theme, character } = useTheme();
  const { turn, gesture, dream } = activity;
  const [played, setPlayed] = useState<Activity["gesture"]>(null);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const isGesturing =
    gesture !== null && gesture !== played && character.actions[gesture.action]?.loop === false;

  // One bubble per turn and question; closing it closes only that one.
  const key = turn && `${turn.id}:${turn.pending?.call_id ?? ""}`;
  const hasWords = turn !== null && (turn.pending || turn.error || turn.reply_text.trim() !== "");
  const isShown = Boolean(hasWords) && key !== dismissed;
  const isDone = turn !== null && isFinished(turn.status);
  useEffect(() => {
    if (!isShown || !isDone) return;
    const timer = setTimeout(() => setDismissed(key), LINGER_MS);
    return () => clearTimeout(timer);
  }, [isShown, isDone, key]);
  // A conversation goes before a remark, which then stays unsaid.
  const remark = !isShown && look?.outcome.kind === "said" ? look : null;
  const [heard, setHeard] = useState(0);
  const isRemarking = remark !== null && remark.at !== heard;
  useEffect(() => {
    if (!look) return;
    const timer = setTimeout(() => setHeard(look.at), LINGER_MS);
    return () => clearTimeout(timer);
  }, [look]);
  // Stays until it is read: whoever it is for was away.
  const [read, setRead] = useState<Activity["dream"]>(null);
  const tidied = !isShown && !isRemarking && dream && dream !== read ? dreamWords(dream) : null;
  const hasBubble = isShown || isRemarking || tidied !== null;
  useEffect(() => void showAvatarBubble(hasBubble).catch(console.error), [hasBubble]);

  const press = useRef<{ x: number; y: number } | null>(null);
  const onPointerMove = (event: PointerEvent) => {
    const from = press.current;
    if (!from || Math.hypot(event.screenX - from.x, event.screenY - from.y) < DRAG_PX) return;
    press.current = null;
    void getCurrentWindow().startDragging();
  };

  // A failure is mourned once, not until the next message.
  const [mourned, setMourned] = useState<string | null>(null);
  const current = mood(activity);
  const resting = current === "sad" && mourned === turn?.id ? "idle" : current;
  const action = isGesturing ? gesture.action : resting;

  // It stands still for the pointer, or nobody could click it.
  const [isTouched, setTouched] = useState(false);
  const step = useStroll(roams && action === "idle" && !hasBubble && !isTouched);
  const canWalk = character.actions.walk !== undefined;
  const gait = step && (canWalk && step.gait === "walk" ? "stride" : step.gait);

  return (
    <div className="stage">
      {isShown && turn && (
        <div className="bubble" role="status">
          <Words
            key={key}
            turn={turn}
            onAnswer={onAnswer}
            onOpen={() => {
              setDismissed(key);
              void openMain(turn.conversation_id);
            }}
          />
        </div>
      )}
      {isRemarking && remark?.outcome.kind === "said" && (
        <div className="bubble" role="status">
          <button type="button" className="bubble-words" onClick={() => setHeard(remark.at)}>
            {remark.outcome.text}
          </button>
        </div>
      )}
      {tidied && (
        <div className="bubble" role="status">
          <button type="button" className="bubble-words" onClick={() => setRead(dream)}>
            我整理過記憶了，{tidied}
          </button>
        </div>
      )}
      <button
        type="button"
        className="figure"
        aria-label={`開啟與 ${theme.name} 的對話`}
        onPointerDown={(event) => {
          if (event.button === 0) press.current = { x: event.screenX, y: event.screenY };
        }}
        onPointerMove={onPointerMove}
        onPointerEnter={() => setTouched(true)}
        onPointerLeave={() => setTouched(false)}
        onClick={(event) => {
          // Still set after a click, cleared once it became a drag. The
          // keyboard presses nothing down and counts no clicks.
          if (press.current || event.detail === 0) void openMain(turn?.conversation_id ?? null);
          press.current = null;
        }}
        onContextMenu={(event) => {
          event.preventDefault();
          void showAvatarMenu();
        }}
      >
        <span className="gait" data-gait={gait ?? undefined} data-to={step?.direction}>
          <Sprite
            key={isGesturing ? `gesture-${gesture.count}` : resting}
            character={character}
            action={gait === "stride" ? "walk" : action}
            height={height}
            onEnd={() => {
              if (isGesturing) setPlayed(gesture);
              else if (turn) setMourned(turn.id);
            }}
          />
        </span>
        {isWatching && (
          <span className="watching" title="會定時看螢幕">
            <Icon name="eye" size={14} />
          </span>
        )}
      </button>
    </div>
  );
}

function Words({
  turn,
  onAnswer,
  onOpen,
}: {
  turn: NonNullable<Activity["turn"]>;
  onAnswer: Props["onAnswer"];
  onOpen(): void;
}) {
  const [isAnswered, setAnswered] = useState(false);
  if (turn.pending) {
    const { ask, detail, reason } = explainTool(turn.pending);
    // Too much to judge in a bubble: a yes belongs where all of it is shown.
    const isCommand = turn.pending.name === COMMAND;
    const { change } = turn.pending;
    const isScreen = turn.pending.name === SCREEN;
    const answer = (allow: boolean) => {
      setAnswered(true);
      onAnswer(allow).catch(() => setAnswered(false));
    };
    return (
      <>
        <p className="bubble-title">{isCommand ? reason : change?.is_new ? "新增這個檔案？" : ask}</p>
        <p className="bubble-detail data" title={change?.path ?? detail}>
          {change ? nameOf(change.path) : detail}
        </p>
        <div className="bubble-actions">
          <button
            type="button"
            className="button button-small"
            disabled={isAnswered}
            onClick={() => answer(false)}
          >
            不允許
          </button>
          <button
            type="button"
            className="button button-small button-key"
            disabled={isAnswered}
            onClick={() => (isCommand || isScreen || change ? onOpen() : answer(true))}
          >
            {isCommand ? "查看指令" : isScreen ? "查看截圖" : change ? "查看內容" : "允許"}
          </button>
        </div>
      </>
    );
  }
  return (
    <button type="button" className="bubble-words" onClick={onOpen}>
      {turn.error
        ? TURN_ERRORS[turn.error.kind].title
        : lastWords(turn.reply_text) || "整理好了，點一下查看"}
    </button>
  );
}
