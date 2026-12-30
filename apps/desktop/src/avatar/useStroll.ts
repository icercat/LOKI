import { useEffect, useState } from "react";
import { haltAvatar, type Outing, walkAvatar } from "../lib/platform";
import { useCharacterMotion } from "../ui/motion";

/** How long it stands around before the next walk. */
const REST_MS = { least: 7_000, most: 24_000 };
/** After it was busy, or someone let go of it. */
const SOON_MS = 4_000;
/** The time to get up again after a fall. */
const LANDING_MS = 320;

export type Step = { gait: "walk" | "fall" | "land"; direction: number } | null;

/** To one side or the other, and rarely all the way. */
export function anywhere(random = Math.random): number {
  const side = random() < 0.5 ? -1 : 1;
  return side * (0.15 + 0.65 * random());
}

/** Goes for a walk now and then while `isFree`, and stops at once when not. */
export function useStroll(isFree: boolean, singleScreen = true): Step {
  const [step, setStep] = useState<Step>(null);
  const { still } = useCharacterMotion();
  // A new range cancels the native walk. Reset its animation as well.
  useEffect(() => {
    if (!isFree || still) return;
    let isOver = false;
    let timer: ReturnType<typeof setTimeout>;
    const later = (then: () => void, ms: number) => {
      timer = setTimeout(then, ms);
    };
    const rest = (ms = REST_MS.least + Math.random() * (REST_MS.most - REST_MS.least)) => {
      setStep(null);
      later(() => void go(), ms);
    };
    const arrive = ({ gait }: Outing) => {
      if (gait === "walk") return rest();
      setStep({ gait: "land", direction: 0 });
      later(() => rest(SOON_MS), LANDING_MS);
    };
    const go = async () => {
      const outing = await walkAvatar(anywhere()).catch(() => null);
      if (isOver) {
        // It set off after somebody had already asked it to stay.
        if (outing) void haltAvatar();
        return;
      }
      if (!outing) return rest();
      setStep(outing);
      later(() => arrive(outing), outing.ms);
    };
    rest(SOON_MS);
    return () => {
      isOver = true;
      clearTimeout(timer);
      setStep(null);
      void haltAvatar().catch(console.error);
    };
  }, [isFree, singleScreen, still]);
  return step;
}
