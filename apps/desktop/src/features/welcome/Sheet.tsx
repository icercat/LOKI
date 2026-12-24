import { type ReactNode, useEffect, useRef } from "react";
import { moveWelcome, useWelcome } from "../../state/welcome";

/** Where Enter already means something of its own. */
const BUSY = "button, a, input, textarea, select, dialog, summary";

interface Props {
  title: string;
  lead?: string;
  /** The one button that leads on. */
  next?: { label: string; run(): void; isDisabled?: boolean };
  /** Shown while the button leads somewhere other than the next step. */
  canPass?: boolean;
  children?: ReactNode;
}

const GO_ON = { label: "下一步", run: () => void moveWelcome(1) };

/** One step: what it is about, what can be done, and the way on. */
export function Sheet({ title, lead, next = GO_ON, canPass = false, children }: Props) {
  const isFirst = useWelcome((state) => state.step === "meet");
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => heading.current?.focus(), []);
  useEnter(next.isDisabled ? null : next.run);

  return (
    <main className="welcome-sheet" aria-labelledby="welcome-title">
      <div className="welcome-body">
        <h1 className="welcome-title" id="welcome-title" ref={heading} tabIndex={-1}>
          {title}
        </h1>
        {lead && <p className="welcome-lead">{lead}</p>}
        {children && <div className="welcome-content">{children}</div>}
      </div>
      <div className="welcome-foot">
        <button type="button" className="button button-key" disabled={next.isDisabled} onClick={next.run}>
          {next.label}
        </button>
        {canPass && (
          <button type="button" className="button" onClick={GO_ON.run}>
            先跳過
          </button>
        )}
        {!isFirst && (
          <button type="button" className="button welcome-back" onClick={() => void moveWelcome(-1)}>
            上一步
          </button>
        )}
      </div>
    </main>
  );
}

function useEnter(run: (() => void) | null): void {
  const latest = useRef(run);
  latest.current = run;
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Enter" || event.repeat || event.isComposing || event.defaultPrevented) return;
      if (event.target instanceof Element && event.target.closest(BUSY)) return;
      event.preventDefault();
      latest.current?.();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
}
