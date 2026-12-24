import { useEffect, useState } from "react";
import { endTrust, useLoki } from "../../state/store";

const LOOK_EVERY_MS = 5_000;

const minutes = (left: number) => `${Math.ceil(left / 60_000)} 分鐘`;

/** What may go on, and for how long. Said once where both end together. */
function wordsFor(commands: number, files: number): string | null {
  const both = commands > 0 && files > 0;
  if (both && minutes(commands) !== minutes(files)) {
    return `可執行指令 ${minutes(commands)}、修改檔案 ${minutes(files)}`;
  }
  if (both) return `可執行指令、修改檔案，剩 ${minutes(files)}`;
  if (commands > 0) return `可執行指令，剩 ${minutes(commands)}`;
  return files > 0 ? `可修改檔案，剩 ${minutes(files)}` : null;
}

/** Shows for as long as something may happen here without asking. */
export function Trust() {
  const commands = useLoki((state) => state.trustedUntil);
  const files = useLoki((state) => state.filesTrustedUntil);
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (commands === null && files === null) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), LOOK_EVERY_MS);
    return () => clearInterval(timer);
  }, [commands, files]);

  const words = wordsFor((commands ?? 0) - now, (files ?? 0) - now);
  if (!words) return null;
  return (
    <div className="trust" role="group" aria-label="不必再問的事">
      <span className="trust-words" title={words}>
        {words}
      </span>
      <button type="button" className="button button-small" onClick={() => void endTrust()}>
        收回
      </button>
    </div>
  );
}
