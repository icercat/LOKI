import { type KeyboardEvent, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Answer, ToolStatus, Waiting } from "../features/thread/Answer";
import { LetGo } from "../features/thread/following";
import { Said } from "../features/thread/Said";
import { useTurnActivity } from "../features/thread/useTurnActivity";
import { poseFor } from "../lib/companion";
import {
  getQuickWake,
  hideQuick,
  onQuickHidden,
  onQuickShown,
  openMain,
  sizeQuick,
} from "../lib/platform";
import { useTheme } from "../lib/theme";
import { wakeReplies } from "../lib/wakeReplies";
import { useHearing, type VoiceClip } from "../state/hearing";
import { useNotice } from "../state/notice";
import { retryTurn, stopTurn, useDirectOmni, useLoki } from "../state/store";
import { Icon } from "../ui/Icon";
import { SendKeys } from "../ui/SendKeys";
import { Sprite } from "../ui/Sprite";
import { TalkButton } from "../ui/TalkButton";
import { useHeard } from "../ui/useHeard";
import { followHost, resumeQuick, sendQuick } from "./session";
import { useQuickMic } from "./useQuickMic";

const IME_KEY = 229;
const WAKE_MS = 4_000;
/** The clear edge around the card, where its shadow falls; `--clear` in quick.css. */
export const QUICK_EDGE = 24;

/** Tells the shell how tall the card is, when that changes and when shown. */
function useWindowHeight() {
  const card = useRef<HTMLDivElement>(null);
  const last = useRef(0);
  const report = useCallback(() => {
    const element = card.current;
    if (!element) return;
    const height = Math.ceil(element.offsetHeight) + QUICK_EDGE * 2;
    if (height === last.current) return;
    last.current = height;
    void sizeQuick(height).catch(console.error);
  }, []);
  useEffect(() => {
    const element = card.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const watcher = new ResizeObserver(report);
    watcher.observe(element);
    return () => watcher.disconnect();
  }, [report]);
  /** The window may have been put back to another size while it was hidden. */
  const measureAgain = useCallback(() => {
    last.current = 0;
    report();
  }, [report]);
  return { card, measureAgain };
}

/** Says what the microphone is doing, where the words will appear. */
function usePlaceholder(name: string, isOnline: boolean, isRunning: boolean): string {
  const phase = useHearing((state) => state.phase);
  const direct = useDirectOmni();
  if (phase === "listening") return "正在聽";
  if (phase === "writing") return direct ? "正在傳送錄音" : "正在聽寫";
  if (!isOnline) return "等待連線";
  return isRunning ? "補充或改方向" : `問 ${name}`;
}

export function Quick() {
  const direct = useDirectOmni();
  const { card, measureAgain } = useWindowHeight();
  const field = useRef<HTMLTextAreaElement>(null);
  const [text, setText] = useState("");
  const autoListening = useHearing(state => state.automatic && state.phase === "listening");
  const [wakeReply, setWakeReply] = useState<string>();
  const wakeTimer = useRef(0);
  const wakeRevision = useRef(0);
  const dismissWake = useCallback(() => {
    wakeRevision.current++;
    window.clearTimeout(wakeTimer.current);
    setWakeReply(undefined);
  }, []);
  const character = useTheme((state) => state.character);
  const name = useTheme((state) => state.theme.name);
  const turns = useLoki((state) => state.turns);
  const openId = useLoki((state) => state.openId);
  const isOnline = useLoki((state) => state.link === "online");
  const notice = useNotice();
  const startError = useLoki((state) => state.session?.error ?? null);
  const { running, mood, tool } = useTurnActivity(turns);
  const placeholder = usePlaceholder(name, isOnline, running !== undefined);

  // The window is built hidden, so nothing takes focus until it is shown.
  useEffect(() => {
    let active = true;
    const initial = wakeRevision.current;
    const readWake = async () => {
      dismissWake();
      const revision = wakeRevision.current;
      const index = await getQuickWake().catch(() => null);
      // Typing, hiding or a newer opening supersedes a slow IPC reply.
      if (!active || revision !== wakeRevision.current || index === null) return;
      const reply = wakeReplies[index];
      if (!reply) return;
      setWakeReply(reply);
      wakeTimer.current = window.setTimeout(dismissWake, WAKE_MS);
    };
    const focus = () => field.current?.focus();
    const listening = onQuickShown(() => {
      if (!active) return;
      void readWake();
      void followHost().then(() => resumeQuick());
      measureAgain();
      focus();
    });
    const hiding = onQuickHidden(() => {
      if (active) dismissWake();
    });
    // Subscribe before checking for an opening that predated the page.
    void Promise.all([listening, hiding]).then(() => {
      if (active && initial === wakeRevision.current) void readWake();
    });
    window.addEventListener("focus", focus);
    // A window that is built only now was shown before this page could hear of it.
    if (document.hasFocus()) focus();
    return () => {
      active = false;
      window.clearTimeout(wakeTimer.current);
      window.removeEventListener("focus", focus);
      void listening.then((stop) => stop());
      void hiding.then((stop) => stop());
    };
  }, [dismissWake, measureAgain]);

  useEffect(() => {
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      // Escape first closes an input method's list of words.
      if (event.key !== "Escape" || event.isComposing || event.keyCode === IME_KEY) return;
      // The window comes after a photo that is open over it.
      if (document.querySelector("dialog[open]")) return;
      void hideQuick();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  // Runs on purpose when this changes: the text decides the height
  useLayoutEffect(() => {
    const element = field.current;
    if (!element) return;
    element.style.height = "auto";
    element.style.height = `${element.scrollHeight}px`;
  }, [text]);

  const send = async (sent: string, clip?: VoiceClip) => {
    if ((!sent.trim() && !clip) || !isOnline) return;
    dismissWake();
    if (!clip?.wake) setText("");
    const accepted = clip ? await sendQuick(sent, clip) : await sendQuick(sent);
    if (!accepted && !clip?.wake) setText((typed) => typed || sent);
  };
  const onText = useHeard({ text, setText, send, canSend: isOnline });
  useQuickMic(onText);

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing || event.keyCode === IME_KEY) return;
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      void send(text);
    }
  };

  return (
    <div className="quick" ref={card}>
      <Unfolded />
      {(notice || startError) && (
        <p className="quick-notice" role="alert">
          {notice ?? startError}
        </p>
      )}
      {(wakeReply || autoListening) && (
        <p className="quick-wake" role="status">
          {autoListening
            ? direct ? "停頓後只送出這段錄音給 Omni，保留草稿 · Esc 取消"
              : (text.trim() || !isOnline ? "正在聽，停頓後加入草稿 · Esc 取消" : "正在聽，停頓後送出 · Esc 取消")
            : wakeReply}
        </p>
      )}
      <ToolStatus tool={tool} />
      <form
        className="quick-bar"
        onSubmit={(event) => {
          event.preventDefault();
          void send(text);
        }}
      >
        <span className="quick-face">
          <Sprite character={character} action={poseFor(character.actions, mood)} height={42} />
        </span>
        <textarea
          ref={field}
          rows={1}
          value={text}
          aria-label="訊息"
          placeholder={placeholder}
          onCompositionStart={dismissWake}
          onChange={(event) => {
            dismissWake();
            setText(event.target.value);
          }}
          onKeyDown={onKeyDown}
        />
        <div className="composer-keys">
          {openId && (
            <button
              type="button"
              className="icon-button"
              aria-label="在主視窗開啟"
              title="在主視窗開啟"
              onClick={() => {
                void openMain(openId);
                void hideQuick();
              }}
            >
              <Icon name="expand" />
            </button>
          )}
          <TalkButton onText={onText} />
          <SendKeys
            canSend={text.trim() !== "" && isOnline}
            onStop={running ? () => void stopTurn(running) : undefined}
          />
        </div>
      </form>
    </div>
  );
}

/** The conversation so far, above the input, newest at the bottom. */
function Unfolded() {
  const turns = useLoki((state) => state.turns);
  const traces = useLoki((state) => state.traces);
  const scroller = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  const letGo = useCallback(() => {
    following.current = false;
  }, []);
  // The newest attempt at each message.
  const shown = turns.filter((turn, place) => turns[place + 1]?.position !== turn.position);

  // Runs on purpose when these change: every update may grow the list
  useLayoutEffect(() => {
    const element = scroller.current;
    if (element && following.current) element.scrollTop = element.scrollHeight;
  }, [turns, traces]);

  if (!shown.length) return null;
  return (
    <div
      className="quick-scroll"
      ref={scroller}
      onScroll={({ currentTarget: box }) => {
        following.current = box.scrollHeight - box.scrollTop - box.clientHeight < 32;
      }}
    >
      <LetGo value={letGo}>
        <ol>
          {shown.map((turn, place) => {
            const isLast = place === shown.length - 1;
            return (
              <li className="quick-moment" key={turn.position}>
                <Said text={turn.user_text} />
                <Answer turn={turn} isLive={isLast && turn.status === "completed"} />
                <Waiting turn={turn} />
                {isLast && (turn.status === "failed" || turn.status === "cancelled") && (
                  <button type="button" className="button" onClick={() => void retryTurn(turn)}>
                    <Icon name="retry" size={15} />
                    重試
                  </button>
                )}
              </li>
            );
          })}
        </ol>
      </LetGo>
    </div>
  );
}
