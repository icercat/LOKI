import { useEffect, useRef, useState } from "react";
import type { Character } from "../lib/theme";

interface Props {
  character: Character;
  /** Falls back to `idle` when the character cannot do this. */
  action: string;
  height: number;
  className?: string;
  /** Called after the last frame of an action that does not repeat. */
  onEnd?(): void;
}

const prefersStill = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

/** One pose of the character, cut out of the sheet and stepped through. */
export function Sprite({ character, action, height, className = "", onEnd }: Props) {
  const move = character.actions[action] ?? character.actions.idle;
  const [frame, setFrame] = useState(0);
  const ended = useRef(onEnd);
  ended.current = onEnd;

  useEffect(() => {
    setFrame(0);
    if (!move) return;
    const still = prefersStill() || move.frames < 2;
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
  }, [move]);

  if (!move) return null;
  const { frame: size, source } = character;
  const scale = height / size.height;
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
          transform: `scale(${scale}) translate(${-frame * size.width}px, ${-move.row * size.height}px)`,
        }}
      />
    </span>
  );
}
