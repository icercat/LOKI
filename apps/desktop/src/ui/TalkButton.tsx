import { type MouseEvent, type PointerEvent, useEffect, useRef } from "react";
import {
  cancelListening,
  type Deliver,
  loudness,
  startListening,
  stopListening,
  useHearing,
} from "../state/hearing";
import { useDirectOmni, useLoki } from "../state/store";
import { usePrivacy } from "../state/privacy";
import { Icon } from "./Icon";

/** Let go sooner than this, and it goes on listening until the next press. */
const HOLD_MS = 350;
const BARS = [0.55, 1, 0.7] as const;

interface Props {
  onText: Deliver;
}

export function useCanDictate() {
  const direct = useDirectOmni();
  return useLoki(state => state.link === "online" && (direct || state.status?.can_hear === true));
}

/** Hold to talk, or press once to start and once more to finish. */
export function TalkButton({ onText }: Props) {
  const canHear = useCanDictate();
  const direct = useDirectOmni();
  const session = useLoki(state => state.session);
  const paused = usePrivacy(state => state.paused);
  const phase = useHearing((state) => state.phase);
  const pressedAt = useRef<number | null>(null);
  const isOn = phase === "opening" || phase === "listening";
  const isBusy = phase !== "idle";

  // Nothing may listen without this button to show it.
  // A recording must never follow a reconnect to another host.
  useEffect(() => cancelListening, [session, canHear, direct]);
  useEffect(() => {
    if (!isBusy) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopImmediatePropagation();
      cancelListening();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [isBusy]);

  if (!canHear && !isBusy) return null;

  const onPointerDown = (event: PointerEvent) => {
    pressedAt.current = null;
    if (event.button !== 0 || phase !== "idle") return;
    event.currentTarget.setPointerCapture(event.pointerId);
    pressedAt.current = event.timeStamp;
    void startListening(onText, "manual", direct);
  };
  const onPointerUp = (event: PointerEvent) => {
    const start = pressedAt.current;
    // Either the end of holding, or the second of two presses.
    if (start === null ? isOn : event.timeStamp - start >= HOLD_MS) stopListening();
  };
  const onClick = (event: MouseEvent) => {
    if (event.detail !== 0) return; // The pointer was handled above; this is the keyboard.
    if (isOn) stopListening();
    else void startListening(onText, "manual", direct);
  };

  const label = paused ? "隱私暫停中" : phase === "writing" ? (direct ? "正在傳送錄音" : "正在聽寫") : isOn ? "完成" : "按住說話";
  const hint = direct ? "放開後將錄音和輸入框內容直接送至主機 Omni，按 Esc 取消" : "按住說話，錄音將送至主機聽寫";
  return (
    <button
      type="button"
      className="icon-button talk"
      aria-label={label}
      title={canHear && !isBusy && !paused ? hint : label}
      aria-pressed={isOn}
      disabled={paused || phase === "writing"}
      onPointerDown={onPointerDown}
      onPointerUp={onPointerUp}
      onPointerCancel={cancelListening}
      onClick={onClick}
    >
      {phase === "listening" ? <Level /> : <Icon name="mic" />}
    </button>
  );
}

/** Follows the voice, so it is clear that the microphone picks it up. */
function Level() {
  const bars = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    let frame = 0;
    const draw = () => {
      const loud = loudness();
      const children = bars.current?.children ?? [];
      BARS.forEach((share, place) => {
        const bar = children[place] as HTMLElement | undefined;
        if (bar) bar.style.transform = `scaleY(${0.2 + 0.8 * Math.min(1, loud * share * 1.4)})`;
      });
      frame = requestAnimationFrame(draw);
    };
    frame = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(frame);
  }, []);
  return (
    <span className="talk-level" ref={bars} aria-hidden="true">
      {BARS.map((share) => (
        <span key={share} />
      ))}
    </span>
  );
}
