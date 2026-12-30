import { type ComponentProps, useEffect, useRef, useState } from "react";
import { type Character, loadCharacter, useTheme } from "../lib/theme";
import type { TurnView } from "../protocol/TurnView";
import { usePrivacy } from "../state/privacy";
import { useCharacterMotion } from "../ui/motion";
import { Sprite } from "../ui/Sprite";
import { shapeFor, useShapeShifting } from "./shapeShift";

const RETURN_MS = 6_000;
const expression = { ball: "happy", peek: "amused", fox: "mischievous" };

function useShape(turn: TurnView | null, showReply: boolean) {
  const enabled = useShapeShifting();
  const theme = useTheme(state => state.theme);
  const paused = usePrivacy(state => state.paused);
  const { still } = useCharacterMotion();
  const previousTheme = useRef(theme.id);
  const [dismissed, dismiss] = useState<string | null>(null);
  const key = turn && `${turn.conversation_id}:${turn.id}`;
  const blocked = !enabled || paused || still || !theme.built_in ||
    (theme.id !== "loki" && theme.id !== "loki-classic") ||
    !!turn?.pending || !!turn?.error || turn?.status === "running_tool" ||
    turn?.status === "reviewing" || turn?.status === "awaiting_approval" ||
    (turn?.status === "completed" && !showReply);
  const shape = !blocked && key !== dismissed && turn?.status === "completed"
    ? shapeFor(turn.user_text, turn.reply_text) : null;

  // Once interrupted, even a late completion or resuming privacy must not
  // replay this turn. Only the conversation and turn IDs survive dismissal.
  const chat = turn?.conversation_id;
  useEffect(() => {
    const changed = previousTheme.current !== theme.id;
    previousTheme.current = theme.id;
    if (!key || key === dismissed) return;
    if (blocked || changed) {
      dismiss(key);
      return;
    }
    const leave = () => dismiss(key);
    const opened = (event: StorageEvent) => {
      if ((event.key === "loki.last-open" && event.newValue !== chat) || (event.key === "loki.quick" && shape)) leave();
    };
    window.addEventListener("storage", opened);
    const timer = shape ? window.setTimeout(leave, RETURN_MS) : undefined;
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("storage", opened);
    };
  }, [key, chat, shape, blocked, dismissed, theme.id]);
  return { shape, classic: theme.id === "loki-classic" };
}

type Props = ComponentProps<typeof Sprite> & {
  turn: TurnView | null;
  showReply: boolean;
  poseKey: string;
};

/** Only the desktop drawing changes. Pose selection, gestures, OBS and the
 *  theme store all keep using the user's character. */
export function ShapeSprite({ turn, showReply, poseKey, character, action, onEnd, ...props }: Props) {
  const { shape, classic } = useShape(turn, showReply);
  const [other, setOther] = useState<{ id: string; character: Character }>();
  const id = classic ? "loki" : "loki-classic";
  const needSheet = shape === "peek" || (shape === "ball" && !classic) || (shape === "fox" && classic);
  useEffect(() => {
    if (!needSheet || other?.id === id) return;
    let live = true;
    void loadCharacter(id).then(loaded => {
      if (live) setOther({ id, character: loaded });
    }, () => {}); // A missing sheet leaves the dialogue and ordinary pose intact.
    return () => { live = false; };
  }, [id, needSheet, other]);

  const alternate = other?.id === id ? other.character : undefined;
  const fox = classic ? alternate : character;
  const ball = classic ? character : alternate;
  const forms = { fox, ball, peek: fox && ball };
  const shifted = shape && forms[shape];
  const pose = shape && action === "idle" && shifted?.actions[expression[shape]] ? expression[shape] : null;
  return (
    <>
      {shifted && shape === "peek" && fox && (
        // The blue tail in the first idle frame of the built-in four-column sheet.
        <span aria-hidden="true" style={{
          position: "absolute", inset: 0, overflow: "hidden",
          clipPath: "polygon(55% 70%, 67% 60%, 85% 60%, 85% 96%, 50% 96%)",
          transform: "translate(15%, -10%)",
        }}>
          <img src={fox.source} alt="" draggable={false} style={{ width: "400%", display: "block" }} />
        </span>
      )}
      <Sprite {...props} key={pose ? `${turn?.id}-${pose}` : poseKey} character={shifted ?? character}
        action={pose ?? action} onEnd={pose ? undefined : onEnd} />
    </>
  );
}
