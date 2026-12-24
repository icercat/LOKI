import { useCallback, useEffect, useState } from "react";
import { Icon } from "../ui/Icon";
import { Panel } from "./Panel";
import type { ComponentOf } from "./types";

const TICK_MS = 200;

const clockOf = (seconds: number) => {
  const parts = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  return (parts[0] ? parts : parts.slice(1)).map((n) => String(n).padStart(2, "0")).join(":");
};

interface State {
  left: number;
  /** When it will run out, while it runs. */
  until: number | null;
}

/** Outlives the component: a timer goes on while another conversation is open. */
const started = new Map<string, State>();

const restOf = ({ left, until }: State) =>
  until === null ? left : Math.max(0, until - Date.now());

export const isTimerRunning = () =>
  [...started.values()].some(({ until }) => until !== null && until > Date.now());

/** One countdown, known by its place in a reply. */
export function useTimer(id: string, seconds: number) {
  const full = seconds * 1000;
  const [state, setState] = useState<State>(() => started.get(id) ?? { left: full, until: null });
  const { until } = state;
  const left = restOf(state);
  const change = useCallback(
    (next: State) => {
      started.set(id, next);
      setState(next);
    },
    [id],
  );

  useEffect(() => {
    if (until === null) return;
    const timer = setInterval(() => {
      const rest = Math.max(0, until - Date.now());
      change({ left: rest, until: rest === 0 ? null : until });
    }, TICK_MS);
    return () => clearInterval(timer);
  }, [until, change]);

  return {
    clock: clockOf(Math.ceil(left / 1000)),
    /** How much is left, from 1 to 0. */
    rest: left / full,
    isOver: left === 0,
    isRunning: until !== null,
    isStarted: until !== null || left < full,
    toggle: () => change({ left, until: until === null ? Date.now() + left : null }),
    reset: () => change({ left: full, until: null }),
  };
}

type Props = ComponentOf<"timer"> & { id: string; isLive: boolean };

export function Timer({ id, title, seconds, isLive }: Props) {
  const { clock, rest, isOver, isRunning, isStarted, toggle, reset } = useTimer(id, seconds);
  // One already started stays in the reader's hands after the chat moves on.
  const canUse = isLive || isStarted;

  return (
    <Panel kind="timer" title={title}>
      <div className="timer">
        <p className="timer-clock" role="timer" aria-label={title ?? "計時器"}>
          {clock}
        </p>
        {isOver && (
          <p className="timer-over" role="status">
            時間到
          </p>
        )}
        <div className="timer-keys">
          <button
            type="button"
            className="button button-key"
            disabled={!canUse || isOver}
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
        <span style={{ transform: `scaleX(${rest})` }} />
      </div>
    </Panel>
  );
}
