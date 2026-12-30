import { useState } from "react";
import { useTheme } from "../../lib/theme";
import { usePet } from "../../state/pet";
import { PetMaker } from "../settings/PetMaker";
import { CharacterMotion } from "../settings/CharacterMotion";
import { type Act, useAct } from "./acting";
import { Options } from "./Options";
import { Sheet } from "./Sheet";

type Look = "keep" | "make";

export function Looks() {
  const name = useTheme((state) => state.theme.name);
  const isDrawing = usePet(({ view }) => view?.state === "drawing");
  const isDrawn = usePet(({ character }) => character !== null);
  // Whoever comes back finds the drawing where it was left.
  const [look, setLook] = useState<Look>(isDrawing || isDrawn ? "make" : "keep");
  const [isNew, setNew] = useState(false);
  const act = reaction({ look, isNew, isDrawing, isDrawn });
  useAct(act.action, act.says);
  const options = [
    { value: "keep", name: `就用 ${name}`, note: "之後也能換" },
    { value: "make", name: "做一個自己的", note: "寵物、喜歡的角色，都可以變成我" },
  ] as const;
  return (
    <Sheet title="你想看到誰？">
      <CharacterMotion welcome />
      <Options label="角色" options={options} value={look} onChange={(next: Look) => setLook(next)}>
        {look === "make" && <PetMaker onUsed={() => setNew(true)} />}
      </Options>
    </Sheet>
  );
}

interface Scene {
  look: Look;
  isNew: boolean;
  isDrawing: boolean;
  isDrawn: boolean;
}

function reaction({ look, isNew, isDrawing, isDrawn }: Scene): Act {
  if (isDrawing) return { action: "working", says: "畫好前可以先往下走" };
  if (isDrawn) return { action: "happy", says: "畫好了，喜歡嗎？" };
  if (isNew) return { action: "happy", says: "這就是新的我" };
  if (look === "make") return { action: "asking", says: "想把我變成誰？" };
  return { action: "idle", says: "我覺得這樣很好看" };
}
