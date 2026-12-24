import { useState } from "react";
import type { Session } from "../../lib/platform";

/** Runs a change that restarts the host, and keeps what went wrong. A change
 *  the user thought better of comes to `null`. */
export function useApply(onApplied: (session: Session) => void) {
  const [isApplying, setApplying] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const apply = async (change: () => Promise<Session | null>): Promise<boolean> => {
    setApplying(true);
    setProblem(null);
    try {
      const session = await change();
      if (session) onApplied(session);
      return true;
    } catch (error) {
      setProblem(String(error));
      return false;
    } finally {
      setApplying(false);
    }
  };
  return { apply, isApplying, problem, forget: () => setProblem(null) };
}
