import { useEffect, useState } from "react";
import { useTheme } from "../../lib/theme";
import { Sprite } from "../../ui/Sprite";
import type { Act } from "./acting";

const HEIGHT = 340;

/** The character, with its feet on the ground and its words above it. */
export function Stage({ act }: { act: Act }) {
  const character = useTheme((state) => state.character);
  const { action, says } = act;
  const [isOver, setOver] = useState(false);
  useEffect(() => setOver(false), [act]);
  return (
    <div className="welcome-stage">
      <p className="welcome-says" role="status">
        {says && (
          <span key={says} className="welcome-words">
            {says}
          </span>
        )}
      </p>
      <Sprite
        className="welcome-character"
        character={character}
        action={isOver ? "idle" : action}
        height={HEIGHT}
        onEnd={() => setOver(true)}
      />
    </div>
  );
}
