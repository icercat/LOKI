import { useEffect, useId, useState } from "react";
import { setTelemetry, type TelemetryStatus, telemetryStatus } from "../../lib/platform";

/** Asks for anonymous statistics. Shows nothing in a build that sends none. */
export function UsageChoice() {
  const id = useId();
  const [status, setStatus] = useState<TelemetryStatus | null>(null);
  const [isOpen, setOpen] = useState(false);
  const [isBusy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  // Opening it shows what has been counted by then.
  useEffect(() => {
    telemetryStatus().then(setStatus, console.error);
  }, [isOpen]);

  if (!status?.offered) return null;

  const change = async () => {
    setBusy(true);
    setProblem(null);
    try {
      setStatus(await setTelemetry(!status.enabled));
    } catch (error) {
      setProblem(String(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="settings-section">
      <div className="rows">
        <div className="setting-row">
          <div>
            <p className="setting-name" id={`${id}-name`}>
              傳送匿名使用統計，協助改善 Loki
            </p>
            <p className="setting-note" id={`${id}-note`}>
              每天最多一次，內容是版本、電腦規格、服務種類、回覆快慢、錯誤種類和各功能的使用次數。對話、記憶、畫面、錄音和檔案都不會送出
            </p>
          </div>
          <button
            type="button"
            className="switch"
            role="switch"
            aria-checked={status.enabled}
            aria-labelledby={`${id}-name`}
            aria-describedby={`${id}-note`}
            disabled={isBusy}
            onClick={() => void change()}
          />
        </div>
      </div>
      {problem && (
        <p className="settings-error" role="alert">
          {problem}
        </p>
      )}
      <div className="settings-form">
        <div className="settings-actions">
          <button
            type="button"
            className="button button-small"
            aria-expanded={isOpen}
            aria-controls={`${id}-preview`}
            onClick={() => setOpen(!isOpen)}
          >
            看看會送出什麼
          </button>
        </div>
        {isOpen && (
          <div className="helper" id={`${id}-preview`}>
            <pre className="prompt data" tabIndex={0} aria-label="會送出的內容">
              {status.preview}
            </pre>
            <p className="setting-note">
              編號是隨機產生的，關閉後會連同這台電腦上的統計一起刪除。已送出的統計保留 180 天
            </p>
          </div>
        )}
      </div>
    </section>
  );
}
