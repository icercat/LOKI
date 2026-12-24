import { useEffect, useState } from "react";
import { endTrust, useLoki } from "../../state/store";

const LOOK_EVERY_MS = 5_000;

/** Shows for as long as commands run here without asking. */
export function Trust() {
  const until = useLoki((state) => state.trustedUntil);
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (until === null) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), LOOK_EVERY_MS);
    return () => clearInterval(timer);
  }, [until]);

  const left = until === null ? 0 : until - now;
  if (left <= 0) return null;
  return (
    <div className="trust" role="group" aria-label="執行指令的允許">
      <span>可執行指令，剩 {Math.ceil(left / 60_000)} 分鐘</span>
      <button type="button" className="button button-small" onClick={() => void endTrust()}>
        收回
      </button>
    </div>
  );
}
