import { serverCall, useRemoteForms } from "./HostForms";
import { useEffect, useState } from "react";
import type { HelperJob, HelperView } from "../../lib/platform";
import { cardMemory, gigabytes } from "../../lib/sizes";
import { installHelper, installLocalEar, lookAtHelper, pauseHelper, removeHelper, useHelpers } from "../../state/helpers";
import { useLoki } from "../../state/store";
import { Meter } from "../../ui/Meter";

interface Props {
  job: HelperJob;
  /** What it is and what it needs. */
  children: React.ReactNode;
}

/** Fetches a helper with one button, or takes it away again. */
export function HelperInstall(props: Props) {
  const remote = useRemoteForms();
  return remote && props.job !== "voice" && props.job !== "vision" ? <ServerHelper job={props.job} installed={remote.saved.helpers[props.job]} /> : <LocalHelper {...props} />;
}

interface Transfer {
  installed: boolean;
  installing: boolean;
  bytes: number;
  bytes_here: number;
}

function ServerHelper({ job, installed }: { job: Exclude<HelperJob, "voice" | "vision">; installed: boolean }) {
  const remote = useRemoteForms();
  const [status, setStatus] = useState<Transfer | null>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const run = async (action: string) => {
    setBusy(true);
    setProblem("");
    try {
      const next = await serverCall<Transfer>(action, job);
      setStatus(next);
      if (next.installed !== installed) remote?.installed(job, next.installed);
    } catch (error) {
      setProblem(String(error));
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => { void run("helper"); }, [job]);
  useEffect(() => {
    if (!status?.installing || busy) return;
    const timer = setTimeout(() => void run("helper"), 1500);
    return () => clearTimeout(timer);
  }, [status, busy]);
  return (
    <div className="helper">
      <p className="setting-note">內建服務會在伺服器上安裝與執行。</p>
      {problem && <p className="settings-error" role="alert">{problem}</p>}
      {status && <p className="setting-note">{status.installed ? "伺服器已安裝，請按套用啟用" :
        `${gigabytes(status.bytes_here)} / ${gigabytes(status.bytes)}`}</p>}
      {installed && <button type="button" className="button" disabled={busy}
        onClick={() => { if (window.confirm("確定要從伺服器移除這個內建服務？")) void run("remove"); }}>
        從伺服器移除
      </button>}
      {!installed && <button type="button" disabled={busy} className="button"
        onClick={() => void run(status?.installing ? "pause" : "install")}>
        {status?.installing ? "暫停下載" : "在伺服器下載並安裝"}
      </button>}
    </div>
  );
}

/** Always use the client store, including when the surrounding form manages a server. */
export function LocalHearingDownload() {
  return (
    <LocalHelper job="hearing" wakeOnly>
      喚醒詞需要本機辨識元件。安裝只使用這台電腦的 CPU，會保留原本的聽寫服務。
    </LocalHelper>
  );
}

function LocalHelper({ job, children, wakeOnly = false }: Props & { wakeOnly?: boolean }) {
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

  if (wakeOnly && view?.installed) return <p className="setting-note">本機語音辨識已就緒</p>;
  const trouble = problem ?? view?.problem;
  return (
    <div className="helper">
      <p className="setting-note">{children}</p>
      {wakeOnly && !view && !problem && <p className="setting-note">正在檢查本機語音辨識元件…</p>}
      {wakeOnly && problem && <button type="button" className="button button-small" disabled={isBusy}
        onClick={() => run(async () => { await lookAtHelper(job); })}>重新檢查本機元件</button>}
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
              onClick={() => run(wakeOnly ? installLocalEar : installHelper)}
            >
              {view.bytes_here > 0 ? "繼續下載" : wakeOnly ? `下載本機喚醒元件（${gigabytes(view.bytes)}）` : `下載並安裝（${gigabytes(view.bytes)}）`}
            </button>
          )}
          {!wakeOnly && !view.installed && !view.installing && view.bytes_here > 0 && (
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
