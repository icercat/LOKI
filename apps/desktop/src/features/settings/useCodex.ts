import { useHostForms } from "./HostForms";
import { useCallback, useEffect, useRef, useState } from "react";
import { type CodexState, } from "../../lib/platform";

export interface CodexLink {
  /** `null` while it is being looked up. */
  status: CodexState | null;
  /** The page of OpenAI is open and waits for the user. */
  isWaiting: boolean;
  problem: string | null;
  check(): void;
  signIn(): void;
}

/** Whether the Codex on this computer can be used, looked up while `isWanted`. */
export function useCodex(isWanted: boolean): CodexLink {
  const { codexStatus } = useHostForms();
  const { codexSignIn } = useHostForms();
  const [status, setStatus] = useState<CodexState | null>(null);
  const [isWaiting, setWaiting] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const latest = useRef(0);

  const follow = useCallback((asking: Promise<CodexState>) => {
    latest.current += 1;
    const mine = latest.current;
    const finish = (then: () => void) => {
      if (latest.current !== mine) return;
      setWaiting(false);
      then();
    };
    setProblem(null);
    asking.then(
      (next) => finish(() => setStatus(next)),
      (error) => finish(() => setProblem(String(error))),
    );
  }, []);

  const check = useCallback(() => {
    setStatus(null);
    follow(codexStatus());
  }, [follow, codexStatus]);
  const signIn = () => {
    setWaiting(true);
    follow(codexSignIn());
  };

  useEffect(() => {
    if (isWanted) check();
    return () => {
      latest.current += 1;
      setWaiting(false);
    };
  }, [isWanted, check]);

  return { status, isWaiting, problem, check, signIn };
}
