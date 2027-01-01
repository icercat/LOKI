import { type ComponentProps, useEffect, useRef, useState } from "react";
import { type Character, loadCharacter, useTheme } from "../lib/theme";
import type { TurnView } from "../protocol/TurnView";
import { usePrivacy } from "../state/privacy";
import { useCharacterMotion } from "../ui/motion";
import { Sprite } from "../ui/Sprite";
import { dailyPortrait } from "./formArt";
import { RETURN_MS, useIdleShift } from "./useIdleShift";
import { type Form, formTheme, selectForm, shapeFor, useShapeOptions, useShapeShifting } from "./shapeShift";

const expression = { ball: "happy", peek: "amused", fox: "mischievous" };

const idleExpression: Record<Form, string> = {
  ball: "happy", fox: "mischievous", peek: "amused", owl: "amused", dragon: "happy", rabbit: "mischievous",
};

function useShape(turn: TurnView | null, showReply: boolean, idle?: boolean, roastId?: string) {
  const enabled = useShapeShifting();
  const options = useShapeOptions();
  const theme = useTheme(state => state.theme);
  const paused = usePrivacy(state => state.paused);
  const { still } = useCharacterMotion();
  const [dismissed, dismiss] = useState<string | null>(null);
  const key = roastId ? `remark:${roastId}` : turn && `${turn.conversation_id}:${turn.id}`;
  const previous = useRef({ key, theme: theme.id, options });
  const allowed = enabled && !paused && !still && theme.built_in;
  const blocked = !allowed ||
    !!turn?.pending || !!turn?.error || turn?.status === "running_tool" ||
    turn?.status === "reviewing" || turn?.status === "awaiting_approval" ||
    ((!!roastId || turn?.status === "completed") && !showReply);
  const stance = blocked || key === dismissed ? null : roastId ? "fox" :
    turn?.status === "completed" ? shapeFor(turn.user_text, turn.reply_text) : null;
  const shape = stance && key ? selectForm(stance, key, options) : null;

  // Once interrupted, even a late completion or resuming privacy must not
  // replay this turn. Only the conversation and turn IDs survive dismissal.
  const chat = turn?.conversation_id;
  useEffect(() => {
    const changed = previous.current.theme !== theme.id ||
      (previous.current.key === key && previous.current.options !== options);
    previous.current = { key, theme: theme.id, options };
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
  }, [key, chat, shape, blocked, dismissed, theme.id, options]);
  // An expired reply blocks only that turn. It must not veto later idle visits.
  const visit = useIdleShift(allowed && idle !== undefined ? idle && !shape : undefined, theme.id, options);
  return {
    form: shape ?? visit?.form ?? null, visit, themeId: theme.id,
    reaction: stance ? expression[stance] : visit ? idleExpression[visit.form] : "idle",
  };
}

// Reuse the active sheet or the most recently loaded alternate. Never
// treat an arbitrary daily theme as the fox when composing the peek pose.
function useSheet(id: string | null, activeId: string, active: Character) {
  const [other, setOther] = useState<{ id: string; character: Character }>();
  useEffect(() => {
    if (!id || id === activeId || other?.id === id) return;
    let live = true;
    void loadCharacter(id).then(character => {
      if (live) setOther({ id, character });
    }, () => {});
    return () => { live = false; };
  }, [id, activeId, other]);
  return id === activeId ? active : other?.id === id ? other.character : undefined;
}

// The original Sprite owns gestures and onEnd.
function Disguise({ character, height, action, reaction, onReveal, companion }: {
  character: Character;
  height: number;
  action: string;
  reaction: string;
  onReveal?: () => void;
  companion: boolean;
}) {
  const [ready, setReady] = useState(false);
  const [reacted, setReacted] = useState(false);
  useEffect(() => { if (ready) onReveal?.(); }, [ready, onReveal]);
  const reacting = ready && action === "idle" && !reacted;
  return (
    <span className="pet-disguise" data-companion={companion || undefined} aria-hidden="true" data-ready={ready || undefined}
      onLoadCapture={() => setReady(true)} onErrorCapture={() => setReady(false)}>
      <Sprite character={character} height={height} action={reacting ? reaction : action}
        onEnd={reacting ? () => setReacted(true) : undefined} />
    </span>
  );
}

type Props = ComponentProps<typeof Sprite> & {
  turn: TurnView | null;
  roastId?: string;
  showReply: boolean;
  /** Undefined outside the desktop pet, false while busy. */
  idle?: boolean;
  poseKey: string;
};

/** Only the desktop drawing changes. Pose selection, gestures, OBS and the
 *  theme store all keep using the user's character. */
export function ShapeSprite({ turn, roastId, showReply, idle, poseKey, character, action, onEnd, ...props }: Props) {
  const { form, themeId, reaction, visit } = useShape(turn, showReply, idle, roastId);
  const shape = form === "fox" || form === "peek" || form === "ball" ? form : null;
  const id = form && formTheme(form);
  const chosen = useSheet(id, themeId, character);
  const fox = useSheet(shape === "peek" ? "loki" : null, themeId, character);
  const shifted = !visit && shape && (shape !== "peek" || fox) ? chosen : undefined;
  const pose = shape && action === "idle" && shifted?.actions[expression[shape]] ? expression[shape] : null;
  return (
    <>
      {chosen && shape === "peek" && fox && (
        // The blue tail in the first idle frame of the built-in four-column sheet.
        <span aria-hidden="true" style={{
          position: "absolute", inset: 0, overflow: "hidden",
          clipPath: "polygon(55% 70%, 67% 60%, 85% 60%, 85% 96%, 50% 96%)",
          transform: "translate(15%, -10%)",
        }}>
          <img src={fox.source} alt="" draggable={false} style={{ width: "400%", display: "block" }} />
        </span>
      )}
      {(!shape || visit) && chosen && (shape !== "peek" || fox) && (
        <Disguise key={visit ? `idle-${visit.serial}` : `${roastId ?? turn?.id}-${form}`}
          companion={!shape} character={chosen} height={props.height} action={action}
          reaction={reaction} onReveal={visit?.reveal} />
      )}
      <Sprite {...props} className={!shifted && dailyPortrait(themeId) ? "daily-companion" : props.className}
        key={pose ? `${roastId ?? turn?.id}-${pose}` : poseKey} character={shifted ?? character}
        action={pose ?? action} onEnd={pose ? undefined : onEnd} />
    </>
  );
}
