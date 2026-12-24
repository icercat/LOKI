import { Icon } from "./Icon";

interface Props {
  canSend: boolean;
  /** Why it cannot be sent yet, where that is not plain to see. */
  waitsFor?: string | null;
  /** Set while a reply is on its way. Both stay in reach then: what is sent
   *  meanwhile joins the reply. */
  onStop?: () => void;
  /** Whether Escape stops it here. */
  hasStopKey?: boolean;
}

export function SendKeys({ canSend, waitsFor, onStop, hasStopKey }: Props) {
  return (
    <>
      {onStop && (
        <button
          type="button"
          className="stop-key"
          aria-label="停止"
          title={hasStopKey ? "停止（Esc）" : "停止"}
          onClick={onStop}
        >
          <svg width="12" height="12" aria-hidden="true">
            <rect width="12" height="12" rx="2.5" fill="currentColor" />
          </svg>
        </button>
      )}
      <button
        type="submit"
        className="send"
        aria-label="送出"
        title={waitsFor ?? "送出（Enter）"}
        disabled={!canSend}
      >
        <Icon name="up" />
      </button>
    </>
  );
}
