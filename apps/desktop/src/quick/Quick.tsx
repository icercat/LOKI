import { type KeyboardEvent, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Answer } from "../features/thread/Answer";
import { hideQuick, onQuickShown, openMain, sizeQuick } from "../lib/platform";
import { useTheme } from "../lib/theme";
import { moodOf } from "../lib/mood";
import { isFinished } from "../state/reduce";
import { useNotice } from "../state/notice";
import { retryTurn, stopTurn, useLoki } from "../state/store";
import { Icon } from "../ui/Icon";
import { Sprite } from "../ui/Sprite";
import { followHost, resumeQuick, sendQuick } from "./session";

const IME_KEY = 229;
/** The clear edge around the card, where its shadow falls. */
export const QUICK_EDGE = 12;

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

export function Quick() {
  const { card, measureAgain } = useWindowHeight();
  const field = useRef<HTMLTextAreaElement>(null);
  const [text, setText] = useState("");
  const character = useTheme((state) => state.character);
  const name = useTheme((state) => state.theme.name);
  const turns = useLoki((state) => state.turns);
  const openId = useLoki((state) => state.openId);
  const isOnline = useLoki((state) => state.link === "online");
  const notice = useNotice();
  const startError = useLoki((state) => state.session?.error ?? null);
  const last = turns.at(-1);
  const running = last && !isFinished(last.status) ? last.id : null;

  // The window is built hidden, so nothing takes focus until it is shown.
  useEffect(() => {
    const focus = () => field.current?.focus();
    const listening = onQuickShown(() => {
      void followHost().then(() => resumeQuick());
      measureAgain();
      focus();
    });
    window.addEventListener("focus", focus);
    return () => {
      window.removeEventListener("focus", focus);
      void listening.then((stop) => stop());
    };
  }, [measureAgain]);

  useEffect(() => {
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      // Escape first closes an input method's list of words.
      if (event.key !== "Escape" || event.isComposing || event.keyCode === IME_KEY) return;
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

  const send = async () => {
    const sent = text;
    if (!sent.trim() || !isOnline) return;
    setText("");
    if (!(await sendQuick(sent))) setText((typed) => typed || sent);
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing || event.keyCode === IME_KEY) return;
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      void send();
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
      <form
        className="quick-bar"
        onSubmit={(event) => {
          event.preventDefault();
          void send();
        }}
      >
        <span className="quick-face">
          <Sprite character={character} action={moodOf(last?.status)} height={48} />
        </span>
        <textarea
          ref={field}
          rows={1}
          value={text}
          aria-label="訊息"
          placeholder={isOnline ? `問 ${name}` : "等待連線"}
          onChange={(event) => setText(event.target.value)}
          onKeyDown={onKeyDown}
        />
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
        {running && !text.trim() ? (
          <button
            type="button"
            className="send"
            aria-label="停止"
            onClick={() => void stopTurn(running)}
          >
            <svg width="12" height="12" aria-hidden="true">
              <rect width="12" height="12" rx="2.5" fill="currentColor" />
            </svg>
          </button>
        ) : (
          <button
            type="submit"
            className="send"
            aria-label="送出"
            disabled={!text.trim() || !isOnline}
          >
            <Icon name="up" />
          </button>
        )}
      </form>
    </div>
  );
}

/** The conversation so far, above the input, newest at the bottom. */
function Unfolded() {
  const turns = useLoki((state) => state.turns);
  const scroller = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  // The newest attempt at each message.
  const shown = turns.filter((turn, place) => turns[place + 1]?.position !== turn.position);

  // Runs on purpose when this changes: every update may grow the list
  useLayoutEffect(() => {
    const element = scroller.current;
    if (element && following.current) element.scrollTop = element.scrollHeight;
  }, [turns]);

  if (!shown.length) return null;
  return (
    <div
      className="quick-scroll"
      ref={scroller}
      onScroll={({ currentTarget: box }) => {
        following.current = box.scrollHeight - box.scrollTop - box.clientHeight < 32;
      }}
    >
      <ol>
        {shown.map((turn, place) => {
          const isLast = place === shown.length - 1;
          return (
            <li className="quick-moment" key={turn.position}>
              <p className="said is-long">
                <span className="visually-hidden">你：</span>
                {turn.user_text}
              </p>
              <Answer turn={turn} isLive={isLast && turn.status === "completed"} />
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
    </div>
  );
}
