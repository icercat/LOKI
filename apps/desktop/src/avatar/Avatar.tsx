import { poseFor, type Expression, type CompanionEvent } from "../lib/companion";
import { useAvatarDrag } from "./useAvatarDrag";
import { useEffect, useState } from "react";
import { COMMAND, dreamWords, explainTool, SCREEN, TURN_ERRORS } from "../lib/explain";
import { nameOf } from "../lib/files";
import { type Look, openMain, openQuick, showAvatarBubble, showAvatarMenu } from "../lib/platform";
import { useTheme } from "../lib/theme";
import { isFinished } from "../state/reduce";
import { Icon } from "../ui/Icon";
import { Sprite } from "../ui/Sprite";
import { type Activity, lastWords, mood } from "./activity";
import { useStroll } from "./useStroll";

/** How long the last words stay up. */
const LINGER_MS = 9_000;


interface Props {
  studio?: boolean;
  activity: Activity;
  height: number;
  /** Whether it may walk about. */
  roams: boolean;
  bounded?: boolean;
  isWatching: boolean;
  /** The last glance at the screen that led to a remark. */
  look: Look | null;
  onAnswer(allow: boolean): Promise<void>;
}

export function Avatar({ studio = false, activity, height, roams, bounded = true, isWatching, look, onAnswer }: Props) {
  const { theme, character } = useTheme();
  const { turn, gesture, dream } = activity;
  const [played, setPlayed] = useState<Activity["gesture"]>(null);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const isGesturing =
    gesture !== null && gesture !== played && character.actions[gesture.action]?.loop === false;

  // One bubble per turn and question; closing it closes only that one.
  const key = turn && `${turn.id}:${turn.pending?.call_id ?? ""}`;
  const hasWords = turn !== null && (turn.pending || turn.error || turn.reply_text.trim() !== "");
  const isShown = !studio && Boolean(hasWords) && key !== dismissed;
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
  useEffect(() => {
    if (!studio) void showAvatarBubble(hasBubble).catch(console.error);
  }, [studio, hasBubble]);

  const drag = useAvatarDrag(() => void openQuick().catch(console.error), bounded);

  const [mourned, setMourned] = useState<string | null>(null);
  const current = mood(activity);
  const resting = current === "sad" && mourned === turn?.id ? "idle" : current;
  const [listening, setListening] = useState(false);
  const [expression, setExpression] = useState<Expression>("neutral");
  const [requested, setRequested] = useState<string | null>(null);
  useEffect(() => {
    if (typeof BroadcastChannel === "undefined") return;
    const link = new BroadcastChannel("loki-character-events");
    let expiry: number | undefined;
    let resetMood: number | undefined;
    link.onmessage = ({ data }: MessageEvent<CompanionEvent>) => {
      if (data.type === "agent.state") {
        setListening(data.state === "listening");
        window.clearTimeout(expiry);
        if (data.state === "listening") expiry = window.setTimeout(() => setListening(false), 61000);
      }
      if (data.type === "avatar.expression") {
        setExpression(data.emotion);
        window.clearTimeout(resetMood);
        resetMood = window.setTimeout(() => setExpression("neutral"), 4500);
      }
      if (data.type === "avatar.action") setRequested(data.action);
    };
    return () => {
      window.clearTimeout(expiry);
      window.clearTimeout(resetMood);
      link.close();
    };
  }, []);
  const [speech, setSpeech] = useState<{ text: string; energy: number; emotion?: Expression } | null>(null);
  useEffect(() => {
    if (typeof BroadcastChannel === "undefined") return;
    const bus = new BroadcastChannel("loki-character-speech");
    let expiry: number | undefined;
    bus.onmessage = ({ data }) => {
      if (data && typeof data.text !== "string") return;
      window.clearTimeout(expiry);
      setSpeech(data);
      if (data) expiry = window.setTimeout(() => setSpeech(null), 1800);
    };
    return () => {
      window.clearTimeout(expiry);
      bus.close();
    };
  }, []);
  const talking = speech !== null && !turn?.pending;
  const feeling = speech?.emotion ?? expression;
  const intent = turn?.pending ? resting : listening ? "listening" : talking ? "talking" :
    isGesturing ? gesture.action : requested ?? (resting === "idle" ? feeling : resting);
  const action = poseFor(character.actions, intent === "listening" && !character.actions.listening ? "thinking" : intent);
  const words = studio && speech ? speech.text : null;
  useEffect(() => {
    if (!requested) return;
    const expiry = setTimeout(() => setRequested(null), 3000);
    return () => clearTimeout(expiry);
  }, [requested]);

  // It stands still for the pointer, or nobody could click it.
  const [isTouched, setTouched] = useState(false);
  const step = useStroll(!studio && roams && action === "idle" && !hasBubble && !isTouched && !drag.held);
  const canWalk = character.actions.walk !== undefined;
  const gait = step && (canWalk && step.gait === "walk" ? "stride" : step.gait);

  return (
    <div className="stage" data-studio={studio || undefined} data-status={intent} data-expression={feeling}>
      {words && <div className="bubble studio-caption" role="status">{words}</div>}
      {!studio && isShown && turn && (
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
      {!studio && isRemarking && remark?.outcome.kind === "said" && (
        <div className="bubble" role="status">
          <button type="button" className="bubble-words" onClick={() => setHeard(remark.at)}>
            {remark.outcome.text}
          </button>
        </div>
      )}
      {!studio && tidied && (
        <div className="bubble" role="status">
          <button type="button" className="bubble-words" onClick={() => setRead(dream)}>
            我整理過記憶了，{tidied}
          </button>
        </div>
      )}
      <button
        type="button"
        className="figure"
        aria-label={`開啟與 ${theme.name} 的快速對話`}
        {...drag.handlers}
        onPointerEnter={() => setTouched(true)}
        onPointerLeave={() => setTouched(false)}
        onContextMenu={(event) => {
          event.preventDefault();
          void showAvatarMenu();
        }}
      >
        <span className="gait"
          data-gait={gait ?? undefined} data-to={step?.direction}>
          <Sprite
            key={isGesturing ? `gesture-${gesture.count}` : resting}
            character={character}
            mouth={talking ? Math.min(speech.energy, 1) : 0}
            action={gait === "stride" ? "walk" : action}
            height={height}
            onEnd={() => {
              if (requested) setRequested(null);
              if (isGesturing) setPlayed(gesture);
              else if (turn) setMourned(turn.id);
            }}
          />
        </span>
        {!studio && isWatching && (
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
