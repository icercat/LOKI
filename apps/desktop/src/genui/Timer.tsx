import { useEffect, useState } from "react";
import { Icon } from "../ui/Icon";
import { Ticket } from "./Ticket";
import type { ComponentOf } from "./types";

const TICK_MS = 200;

const clockOf = (seconds: number) => {
  const parts = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  return (parts[0] ? parts : parts.slice(1)).map((n) => String(n).padStart(2, "0")).join(":");
};

export function Timer({ title, seconds, isLive }: ComponentOf<"timer"> & { isLive: boolean }) {
  const full = seconds * 1000;
  const [left, setLeft] = useState(full);
  /** When it will run out, while it runs. */
  const [until, setUntil] = useState<number | null>(null);

  useEffect(() => {
    if (until === null) return;
    const timer = setInterval(() => {
      const rest = Math.max(0, until - Date.now());
      setLeft(rest);
      if (rest === 0) setUntil(null);
    }, TICK_MS);
    return () => clearInterval(timer);
  }, [until]);

  const isRunning = until !== null;
  const isStarted = isRunning || left < full;
  // One already started stays in the reader's hands after the chat moves on.
  const canUse = isLive || isStarted;
  const toggle = () => {
    if (until === null) {
      setUntil(Date.now() + left);
    } else {
      setLeft(Math.max(0, until - Date.now()));
      setUntil(null);
    }
  };
  const reset = () => {
    setUntil(null);
    setLeft(full);
  };

  return (
    <Ticket kind="timer" title={title}>
      <div className="timer">
        <p className="timer-clock" role="timer" aria-label={title ?? "計時器"}>
          {clockOf(Math.ceil(left / 1000))}
        </p>
        {left === 0 && (
          <p className="timer-over" role="status">
            時間到
          </p>
        )}
        <div className="timer-keys">
          <button
            type="button"
            className="button button-key"
            disabled={!canUse || left === 0}
            onClick={toggle}
          >
            <Icon name={isRunning ? "pause" : "play"} size={16} />
            {isRunning ? "暫停" : isStarted ? "繼續" : "開始"}
          </button>
          <button type="button" className="button" disabled={!canUse} onClick={reset}>
            重設
          </button>
        </div>
      </div>
      <div className="timer-track" aria-hidden="true">
        <span style={{ transform: `scaleX(${left / full})` }} />
      </div>
    </Ticket>
  );
}
