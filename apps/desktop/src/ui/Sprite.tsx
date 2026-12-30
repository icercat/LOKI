import { useEffect, useRef, useState } from "react";
import type { Character } from "../lib/theme";
import { useCharacterMotion } from "./motion";

interface Props {
  character: Character;
  /** Falls back to `idle` when the character cannot do this. */
  action: string;
  height: number;
  className?: string;
  mouth?: number;
  /** Called after the last frame of an action that does not repeat. */
  onEnd?(): void;
}

/** One pose of the character, cut out of the sheet and stepped through. */
export function Sprite({ character, action, height, className = "", mouth = 0, onEnd }: Props) {
  const move = character.actions[action] ?? character.actions.idle;
  const { still: reduced } = useCharacterMotion();
  const [frame, setFrame] = useState(0);
  const ended = useRef(onEnd);
  ended.current = onEnd;

  useEffect(() => {
    setFrame(0);
    if (!move) return;
    const still = reduced || move.frames < 2;
    if (still && move.loop) return;
    let at = 0;
    const timer = setInterval(() => {
      at += 1;
      if (at < move.frames || move.loop) {
        if (!still) setFrame(at % move.frames);
        return;
      }
      clearInterval(timer);
      ended.current?.();
    }, 1000 / move.fps);
    return () => clearInterval(timer);
  }, [move, reduced]);

  if (!move) return null;
  const { frame: size, source } = character;
  const scale = height / size.height;
  const lips = Math.min(1, Math.max(0, mouth)) * (reduced ? 0 : 0.32);
  const origin = Math.round(height * 0.54);
  const transform = `scale(${scale}) translate(${-frame * size.width}px, ${-move.row * size.height}px)`;
  return (
    <span
      className={`sprite ${className}`}
      style={{ width: size.width * scale, height }}
      aria-hidden="true"
    >
      <img
        src={source}
        alt=""
        draggable={false}
        style={{
          transform,
          clipPath: lips > 0 ? `inset(0 0 ${(move.row + 1) * size.height - origin / scale}px 0)` : undefined,
        }}
      />
      {lips > 0 && (
        <span style={{
          position: "absolute", inset: 0, pointerEvents: "none",
          clipPath: "inset(50% 0 0)", transformOrigin: "50% 50%",
          transform: "scaleY(" + (1 + lips * 0.28) + ")",
        }}>
          <img alt="" draggable={false} src={source} style={{ transform }} />
        </span>
      )}
    </span>
  );
}
