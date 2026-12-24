import { useEffect, useRef, useState } from "react";
import {
  loadLastLook,
  type Look,
  lookNow,
  onLooked,
  onWatchChanged,
  type Settings,
  setWatch,
  type WatchSettings,
} from "../../lib/platform";
import { Segments } from "../../ui/Segments";

const INTERVALS = ["1", "5", "15", "30"].map((value) => ({ value, label: `${value} 分鐘` }));
const TIME = new Intl.DateTimeFormat("zh-TW", { hour: "2-digit", minute: "2-digit" });

function receiver({ kind, base_url: url }: Settings["model"]): string {
  if (kind === "codex") return " OpenAI ";
  try {
    const { hostname, host } = new URL(url);
    return /^(localhost|127\.|\[::1\])/.test(hostname) ? "這台電腦" : ` ${host} `;
  } catch {
    return ` ${url} `;
  }
}

function outcomeOf({ outcome }: Look): string {
  switch (outcome.kind) {
    case "said":
    case "failed":
      return outcome.text;
    case "quiet":
      return "沒有特別想說的";
    case "unchanged":
      return "畫面沒有變化";
  }
}

export function WatchSection({ values }: { values: Settings }) {
  const [watch, setSaved] = useState(values.watch);
  const [model, setModel] = useState(values.watch.model);
  const [look, setLook] = useState<Look | null>(null);
  const [isLooking, setLooking] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const isReal = values.model.kind !== "scripted";

  useEffect(() => {
    void loadLastLook().then(setLook);
    const following = [onLooked(setLook), onWatchChanged((saved) => {
        latest.current = saved;
        setSaved(saved);
      })];
    return () => {
      for (const each of following) void each.then((stop) => stop());
    };
  }, []);

  const attempt = async (action: () => Promise<void>) => {
    setProblem(null);
    try {
      await action();
    } catch (error) {
      setProblem(String(error));
    }
  };
  // Leaving the field and pressing the switch are one click: the second change
  // must build on the first before it is saved.
  const latest = useRef(watch);
  const change = (next: Partial<WatchSettings>) => {
    latest.current = { ...latest.current, ...next };
    return attempt(async () => setSaved(await setWatch(latest.current)));
  };
  const lookOnce = async () => {
    setLooking(true);
    await attempt(async () => setLook(await lookNow()));
    setLooking(false);
  };

  if (!isReal) {
    return (
      <section className="settings-section" aria-labelledby="watch-heading">
        <h3 className="settings-heading" id="watch-heading">
          看螢幕
        </h3>
        <p className="setting-note">模擬模型看不到畫面，請先到「模型」連接看得懂圖片的模型</p>
      </section>
    );
  }

  return (
    <>
      <section className="settings-section" aria-labelledby="watch-heading">
        <h3 className="settings-heading" id="watch-heading">
          看螢幕
        </h3>
        <div className="rows">
          <div className="setting-row">
            <div>
              <p className="setting-name" id="watch-enabled">
                定時看螢幕，有事才開口
              </p>
              <p className="setting-note">
                截圖會傳給{receiver(values.model)}上的 {watch.model || values.model.model}
                ，不會存檔
              </p>
            </div>
            <button
              type="button"
              className="switch"
              role="switch"
              aria-checked={watch.enabled}
              aria-labelledby="watch-enabled"
              onClick={() => void change({ enabled: !watch.enabled })}
            />
          </div>
        </div>
        {watch.enabled && !values.avatar.shown && (
          <p className="setting-note">桌面角色隱藏時不會看螢幕，請到「主題」開啟</p>
        )}
        <div className="settings-form">
          <div className="field">
            <span className="field-label">間隔</span>
            <Segments
              role="radio"
              label="間隔"
              options={INTERVALS}
              value={String(watch.every_minutes)}
              onChange={(value) => void change({ every_minutes: Number(value) })}
            />
          </div>
          <label className="field">
            <span className="field-label">看圖的模型</span>
            <input
              className="input data"
              value={model}
              placeholder={values.model.model}
              spellCheck={false}
              onChange={(event) => setModel(event.target.value)}
              onBlur={() => {
                if (model.trim() !== latest.current.model) void change({ model });
              }}
            />
          </label>
        </div>
        {problem && (
          <p className="settings-error" role="alert">
            {problem}
          </p>
        )}
      </section>
      <section className="settings-section" aria-labelledby="look-heading">
        <div className="settings-headline">
          <h3 className="settings-heading" id="look-heading">
            上次看到的畫面
          </h3>
          <button
            type="button"
            className="button button-small"
            disabled={isLooking}
            onClick={() => void lookOnce()}
          >
            {isLooking ? "正在看" : "現在看一次"}
          </button>
        </div>
        {look && (
          <figure className="look">
            {look.picture && <img src={look.picture} alt="傳給模型的截圖" />}
            <figcaption>
              <span className={look.outcome.kind === "failed" ? "settings-error" : undefined}>
                {outcomeOf(look)}
              </span>
              <span className="setting-note">
                {TIME.format(look.at)} · {(look.took_ms / 1000).toFixed(1)} 秒
              </span>
            </figcaption>
          </figure>
        )}
      </section>
    </>
  );
}
