import { createContext, useContext, useLayoutEffect } from "react";

/** What the character does on the stage, and what it says about it. */
export interface Act {
  action: string;
  says: string;
}

export const ActContext = createContext<(act: Act) => void>(() => undefined);

/** Lets a step direct the character. */
export function useAct(action: string, says = ""): void {
  const direct = useContext(ActContext);
  useLayoutEffect(() => direct({ action, says }), [direct, action, says]);
}
