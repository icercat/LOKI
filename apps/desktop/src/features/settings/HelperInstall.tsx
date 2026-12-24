import { useEffect, useState } from "react";
import type { HelperJob, HelperView } from "../../lib/platform";
import { cardMemory, gigabytes } from "../../lib/sizes";
import { installHelper, lookAtHelper, pauseHelper, removeHelper, useHelpers } from "../../state/helpers";
import { useLoki } from "../../state/store";
import { Meter } from "../../ui/Meter";

interface Props {
  job: HelperJob;
  /** What it is and what it needs. */
  children: React.ReactNode;
}

/** Fetches a helper with one button, or takes it away again. */
export function HelperInstall({ job, children }: Props) {
  const view = useHelpers((state) => state[job]);
  const [problem, setProblem] = useState<string | null>(null);
  const [isBusy, setBusy] = useState(false);

  useEffect(() => {
    lookAtHelper(job).catch((error) => setProblem(String(error)));
  }, [job]);

  const run = (action: (job: HelperJob) => Promise<void>) => {
    setBusy(true);
    setProblem(null);
    action(job)
      .catch((error) => setProblem(String(error)))
      .finally(() => setBusy(false));
  };

  const trouble = problem ?? view?.problem;
  return (
    <div className="helper">
      <p className="setting-note">{children}</p>
      {view && !view.offered && <p className="setting-note">這台電腦無法使用內建服務</p>}
      {view?.offered && !view.installed && <Need view={view} />}
      {view?.installing && <Progress view={view} />}
      {trouble && (
        <p className="settings-error" role="alert">
          {trouble}
        </p>
      )}
      {view?.offered && (
        <div className="helper-actions">
          {view.installed ? (
            <button type="button" className="button" disabled={isBusy} onClick={() => run(removeHelper)}>
              {isBusy ? "移除中…" : `移除並釋出 ${gigabytes(view.bytes)}`}
            </button>
          ) : view.installing ? (
            <button type="button" className="button" disabled={isBusy} onClick={() => run(pauseHelper)}>
              暫停
            </button>
          ) : (
            <button
              type="button"
              className="button button-key"
              disabled={isBusy}
              onClick={() => run(installHelper)}
            >
              {view.bytes_here > 0 ? "繼續下載" : `下載並安裝（${gigabytes(view.bytes)}）`}
            </button>
          )}
          {!view.installed && !view.installing && view.bytes_here > 0 && (
            <button type="button" className="button" disabled={isBusy} onClick={() => run(removeHelper)}>
              刪除已下載的 {gigabytes(view.bytes_here)}
            </button>
          )}
        </div>
      )}
    </div>
  );
}

/** Whether it fits on the card, told before anything is fetched. */
function Need({ view }: { view: HelperView }) {
  const vram = useLoki((state) => state.status?.vram);
  if (view.vram_mb === 0) return null;
  const free = vram ? vram.total_mb - vram.used_mb : null;
  const need = `執行時約占 ${cardMemory(view.vram_mb)} GB 顯示記憶體`;
  if (free === null) return <p className="setting-note">{need}</p>;
  return (
    <p className={free < view.vram_mb ? "settings-error" : "setting-note"}>
      {need}，目前剩 {cardMemory(free)} GB
    </p>
  );
}

function Progress({ view }: { view: HelperView }) {
  // The check of the files and the unpacking come after the last byte.
  const isArriving = view.bytes_here < view.bytes;
  const text = isArriving
    ? `已下載 ${gigabytes(view.bytes_here)}，共 ${gigabytes(view.bytes)}`
    : "檢查檔案…";
  return (
    <div className="helper-progress">
      <Meter label="下載進度" value={view.bytes_here} max={view.bytes} text={text} />
      <p className="setting-note">{text}</p>
    </div>
  );
}
