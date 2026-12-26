import { useEffect, useRef, useState } from "react";
import {
  gameWindows,
  loadLastLook,
  type Look,
  lookNow,
  onLooked,
  onWatchChanged,
  type Settings,
  setWatch,
  type Commentary,
  type WatchSettings,
} from "../../lib/platform";
import { useLoki } from "../../state/store";
import { Segments } from "../../ui/Segments";

const INTERVALS = ["1", "5", "15", "30"].map((value) => ({ value, label: `${value} 分鐘` }));
const TIME = new Intl.DateTimeFormat("zh-TW", { hour: "2-digit", minute: "2-digit" });

/** Where pictures end up, and the host they pass on the way. */
function receiver({ kind, base_url: url }: Settings["model"], server: string | null): string {
  const passing = server === null ? "" : `伺服器 ${server}，再傳給`;
  if (kind === "codex") return `${passing} OpenAI `;
  try {
    const { hostname, host } = new URL(url);
    if (!/^(localhost|127\.|\[::1\])/.test(hostname)) return `${passing} ${host} `;
    return server === null ? "這台電腦" : `伺服器 ${server} `;
  } catch {
    return `${passing} ${url} `;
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
  const [windows, setWindows] = useState<Awaited<ReturnType<typeof gameWindows>>>([]);
  const [watch, setSaved] = useState(values.watch);
  const [model, setModel] = useState(values.watch.model);
  const [look, setLook] = useState<Look | null>(null);
  const [isLooking, setLooking] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const isReal = values.model.kind !== "scripted";
  const hostName = useLoki((state) => state.welcome?.host_name ?? "");
  const isRemote = values.mode === "remote";
  const receiving = {
    service: values.model.kind === "codex" ? "codex" : values.model.base_url,
    host: isRemote ? values.remote_url : "",
  };
  // A yes to one server and its service is no yes to another.
  const isOnHere = ({ enabled, service, host }: WatchSettings) =>
    enabled && (!isRemote || (service === receiving.service && host === receiving.host));
  const isOn = isOnHere(watch);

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
  const saving = useRef(Promise.resolve());
  const change = (next: Partial<WatchSettings>) => {
    const { current } = latest;
    latest.current = { ...current, ...receiving, enabled: isOnHere(current), ...next };
    const snapshot = latest.current;
    saving.current = saving.current.then(() => attempt(async () => setSaved(await setWatch(snapshot))));
    return saving.current;
  };
  const styles = watch.commentary?.length ? watch.commentary : ["normal"];
  const toggleStyle = (style: Commentary) => {
    const current = latest.current.commentary;
    const selected: Commentary[] = current?.length ? current : ["normal"];
    const next = selected.includes(style)
      ? selected.filter((item) => item !== style)
      : [...selected, style];
    if (next.length) void change({ commentary: next });
  };
  const listGames = () => attempt(async () => setWindows(await gameWindows()));
  const toggleGame = async () => {
    const game = !watch.game;
    await change({ game, target: null, enabled: false });
    if (game) await listGames();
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
                定時看螢幕，讓 Loki 主動搭話
              </p>
              <p className="setting-note">
                截圖會傳給{receiver(values.model, isRemote ? hostName : null)}上的{" "}
                {watch.model || values.model.model}
                ，不會存檔
              </p>
            </div>
            <button
              type="button"
              className="switch"
              role="switch"
              aria-checked={isOn}
              disabled={!!watch.game && !watch.target && !isOn}
              aria-labelledby="watch-enabled"
              onClick={() => void change({ enabled: !isOn })}
            />
          </div>
        </div>
        {isOn && !values.avatar.shown && (
          <p className="setting-note">桌面角色隱藏時不會看螢幕，請到「主題」開啟</p>
        )}
        <div className="settings-form">
          <div className="field">
            <span className="field-label" id="commentary-label">主動搭話</span>
            <div className="commentary-options" role="group" aria-labelledby="commentary-label">
              {([
                ["normal", "偶爾說話"],
                ["helpful", "給建議"],
                ["playful", "愛吐槽"],
                ["roast", "嘴我一下"],
              ] as const).map(([style, label]) => (
                <label key={style}>
                  <input
                    type="checkbox"
                    checked={styles.includes(style)}
                    disabled={styles.length === 1 && styles.includes(style)}
                    onChange={() => toggleStyle(style)}
                  />
                  {label}
                </label>
              ))}
            </div>
            <p className="setting-note">可複選，至少保留一項。Loki 每次會挑一種適合畫面的方式搭話。</p>
          </div>
          <div className="setting-row">
            <div>
              <p className="setting-name" id="game-mode">遊戲吐槽</p>
              <p className="setting-note">每次只截取指定的前景視窗，在 1.3 秒內取樣七次，只傳送開頭、變化明顯的一刻與結尾組成的拼圖。切換視窗就暫停，重新啟動後需重新選擇。需要能看圖的模型。</p>
            </div>
            <button type="button" className="switch" role="switch" aria-checked={!!watch.game}
              aria-labelledby="game-mode" onClick={() => void toggleGame()} />
          </div>
          {watch.game && (
            <div className="field">
              <label className="field-label" htmlFor="game-window">遊戲視窗</label>
              <button type="button" className="button button-small"
                onClick={() => void listGames()}>
                重新整理視窗清單
              </button>
              <select id="game-window" className="input"
                value={watch.target?.join(":") ?? ""}
                onChange={(event) => {
                  const selected = windows.find(([key]) => key.join(":") === event.target.value);
                  void change({ target: selected?.[0] ?? null, enabled: false });
                }}>
                <option value="">選擇後再開啟定時查看</option>
                {watch.target && !windows.some(([key]) => key.join(":") === watch.target?.join(":")) && (
                  <option value={watch.target.join(":")}>已選取視窗 · {watch.target[0]}</option>
                )}
                {windows.map(([key, title]) => (
                  <option key={key.join(":")} value={key.join(":")}>{title}</option>
                ))}
              </select>
              <p className="setting-note">選取遊戲並開啟定時查看後切回遊戲。每 15 秒查看一次，吐槽後按下方間隔休息。</p>
            </div>
          )}
          <div className="field">
            <span className="field-label">{watch.game ? "吐槽後休息" : "間隔"}</span>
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
            disabled={isLooking || !!watch.game}
            title={watch.game ? "請切回遊戲，等待定時查看" : undefined}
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
