import { usePose } from "./usePose";
import { invoke } from "@tauri-apps/api/core";
import "./remarkFeedback.css";
import { useObsPose, useObsSource } from "./Obs";
import { useAvatarDrag } from "./useAvatarDrag";
import { useEffect, useMemo, useState } from "react";
import { COMMAND, dreamWords, explainTool, SCREEN, TURN_ERRORS } from "../lib/explain";
import { nameOf } from "../lib/files";
import { type Look, openMain, openQuick, showAvatarBubble, showAvatarMenu } from "../lib/platform";
import { useTheme } from "../lib/theme";
import { isFinished } from "../state/reduce";
import { Icon } from "../ui/Icon";
import { roastRemarkId } from "./shapeShift";
import { ShapeSprite } from "./ShapeSprite";
import { type Activity, lastWords } from "./activity";
import { useBubble } from "./useBubble";
import { useStroll } from "./useStroll";
import { useUpdateDeadline } from "./useUpdateDeadline";

interface Props {
  studio?: boolean;
  activity: Activity;
  height: number;
  /** Whether it may walk about. */
  roams: boolean;
  singleScreen?: boolean;
  bounded?: boolean;
  isWatching: boolean;
  /** The last glance at the screen that led to a remark. */
  look: Look | null;
  onAnswer(allow: boolean): Promise<void>;
}

export function Avatar({
  studio = false, activity, height, roams, bounded = true, singleScreen = true, isWatching, look, onAnswer,
}: Props) {
  const { theme, character } = useTheme();
  const { turn, dream } = activity;
  const { action, intent, feeling, speech, talking, onEnd, key: poseKey } = usePose(activity);
  const obs = useObsSource(!studio);
  useObsPose(action, obs);
  const words = studio && speech ? speech.text : null;

  // Time exactly what Words displays, even for a failed turn or a card-only reply.
  const key = turn && `${turn.id}:${turn.pending?.call_id ?? (intent === "tool" ? "tool" : "")}`;
  const reply = useMemo(() => {
    if (studio || !turn || turn.pending) return "";
    if (intent === "tool") return "正在使用工具";
    if (turn.error) return TURN_ERRORS[turn.error.kind].title;
    if (!turn.reply_text.trim()) return "";
    return lastWords(turn.reply_text) || "整理好了，點一下查看";
  }, [studio, turn, intent]);
  const conversation = useBubble(!studio && (reply || turn?.pending) ? key : null, reply, {
    waiting: !!turn && (!!turn.pending || !isFinished(turn.status)),
    speech: speech?.text,
    source: turn?.reply_text,
  });
  const remark = look?.outcome.kind === "said" ? look.outcome.text : "";
  const comment = useBubble(!studio && look && remark ? look.at : null, remark, {
    covered: conversation.visible,
    speech: speech?.text,
  });
  const [rated, setRated] = useState<string | null>(null);
  const roastId = !studio && isWatching && comment.visible && look?.feedback_id !== rated &&
    (!turn || isFinished(turn.status))
    ? roastRemarkId(look) : undefined;
  // Stays until it is read: whoever it is for was away.
  const [read, setRead] = useState<Activity["dream"]>(null);
  const update = useUpdateDeadline(studio);
  const countdown = !studio && !conversation.visible && !comment.visible && update.seconds > 0;
  const tidied = !countdown && !conversation.visible && !comment.visible && dream && dream !== read ? dreamWords(dream) : null;
  const hasBubble = conversation.visible || comment.visible || tidied !== null || countdown;
  useEffect(() => {
    if (!studio) void showAvatarBubble(hasBubble).catch(console.error);
  }, [studio, hasBubble]);

  const drag = useAvatarDrag(() => void openQuick().catch(console.error), bounded);

  // It stands still for the pointer, or nobody could click it.
  const [isTouched, setTouched] = useState(false);
  const freeToWalk = !studio && roams && action === "idle" && intent !== "tool" && !hasBubble && !isTouched && !drag.held;
  // Walking is independent of chatting. Do not restart the idle clock on
  // every step, or roaming pets would rarely reach even the shortest pace.
  const idle = !hasBubble && !drag.held && !isTouched && action === "idle" &&
    !talking && intent !== "listening" && (!turn || (isFinished(turn.status) && !turn.pending));
  const step = useStroll(freeToWalk, singleScreen);
  const canWalk = character.actions.walk !== undefined;
  const gait = step && (canWalk && step.gait === "walk" ? "stride" : step.gait);

  return (
    <div className="stage" data-studio={studio || undefined} data-status={intent} data-expression={feeling}>
      {words && <div className="bubble studio-caption" role="status">{words}</div>}
      {countdown && (
        <div className="bubble">
          <button type="button" className="bubble-words" onClick={update.postpone}>
            <span role="timer">{update.seconds} 秒後重啟更新</span> · 延後 1 小時
          </button>
        </div>
      )}
      {conversation.visible && turn && (
        <div className="bubble" role="status">
          <Words
            key={key}
            turn={turn}
            reply={reply}
            onAnswer={onAnswer}
            onOpen={() => {
              conversation.dismiss();
              void openMain(turn.conversation_id);
            }}
          />
        </div>
      )}
      {comment.visible && look?.debug?.manual === false && look.feedback_id ? (
        <RemarkBubble key={look.feedback_id} id={look.feedback_id} words={remark} dismiss={comment.dismiss} onRate={setRated} />
      ) : comment.visible && (
        <div className="bubble" role="status">
          <button type="button" className="bubble-words" onClick={comment.dismiss}>
            {remark}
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
          <ShapeSprite
            idle={studio ? undefined : idle}
            turn={roastId ? null : turn}
            roastId={roastId}
            showReply={!studio && (conversation.visible || !!roastId) && intent !== "listening"}
            poseKey={poseKey}
            character={character}
            mouth={talking && speech ? Math.min(speech.energy, 1) : 0}
            action={gait === "stride" ? "walk" : action}
            height={height}
            onEnd={onEnd}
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

/** Only send the offer id. The Client already knows the picture and words. */
function RemarkBubble({ id, words, dismiss, onRate }: {
  id: string; words: string; dismiss(): void; onRate(id: string): void;
}) {
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState("");
  const rate = async (kind: "less" | "wrong") => {
    if (busy) return;
    onRate(id);
    setBusy(true);
    try {
      await invoke("rate_remark", { id, kind });
      setResult(kind === "less" ? "接下來 7 天會少聊相似話題" : "這則不存檔，24 小時內略過相似畫面");
    } catch (error) {
      setResult(error === "這則搭話已失效" ? error : "無法儲存這次回饋");
    }
  };
  const close = () => {
    if (!busy) void invoke("rate_remark", { id, kind: null }).catch(() => {});
    dismiss();
  };
  return (
    <div className="bubble remark-feedback" role="status">
      <button type="button" className="bubble-words" onClick={close}>{result || words}</button>
      {!result && (
        <div className="bubble-actions">
          <button type="button" className="button button-small" disabled={busy}
            title="7 天內減少相似話題" onClick={() => void rate("less")}>少聊這個</button>
          <button type="button" className="button button-small" disabled={busy}
            title="不存這則搭話，24 小時內略過相似畫面" onClick={() => void rate("wrong")}>這張看錯了</button>
        </div>
      )}
    </div>
  );
}

function Words({
  turn,
  reply,
  onAnswer,
  onOpen,
}: {
  turn: NonNullable<Activity["turn"]>;
  reply: string;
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
      {reply}
    </button>
  );
}
