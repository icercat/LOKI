import { useEffect, useState } from "react";
import { wakeListenSetting } from "../../lib/platform";
import { japaneseWakeReplies, wakeReplies } from "../../lib/wakeReplies";
import { audioOptions, useAudio } from "../../state/audioOptions";
import { useHearing } from "../../state/hearing";
import { useDirectOmni } from "../../state/store";
import { useSpeech } from "../../state/speech";
import { previewWake, useWake } from "../../state/wake";
import { parseWakeAliases, wakeMatch, wakeMishearings, wakeNames } from "../../state/wakePhrases";
import { useWakeTraining, beginTraining, cancelTraining, eraseTraining } from "../../state/wakeTraining";
import { SwitchRow } from "./SwitchRow";

const matchNotes = {
  sure: "會喚醒。 ",
  maybe: "4 秒內再喊一次，確認後才會喚醒。 ",
  none: "不會喚醒。 ",
};

function WakeDictation() {
  const direct = useDirectOmni();
  const { wake } = useAudio();
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [attempt, retry] = useState(0);

  useEffect(() => {
    let current = true;
    void wakeListenSetting().then(
      value => { if (current) setEnabled(value); },
      () => { if (current) setError("無法讀取自動聽寫設定。"); },
    );
    return () => { current = false; };
  }, [attempt]);

  const disabled = enabled === null || saving || (!wake && !enabled);
  const toggle = async () => {
    if (disabled) return;
    setSaving(true);
    setError("");
    try {
      setEnabled(await wakeListenSetting(!enabled));
    } catch {
      setError("無法儲存自動聽寫設定，請再試一次。");
    } finally {
      setSaving(false);
    }
  };

  const action = direct ? "錄下並傳送" : "聽寫";
  let note = `Loki 打完招呼後，只${action}下一句。`;
  if (enabled === null) note = error ? "目前無法使用。" : "正在讀取設定…";
  else if (saving) note = "正在儲存設定…";
  else if (!wake) note = enabled ? `「喂 Loki」已關閉，重新開啟後才會自動${action}。` : "請先開啟「喂 Loki」。";
  else if (!enabled) note = `目前喚醒只會開啟快速對話。啟用後，Loki 打完招呼就會${action}下一句。`;

  return (
    <>
      <SwitchRow name={direct ? "喚醒後直接傳送下一句" : "喚醒後自動聽寫"} note={note} isOn={enabled === true}
        isDisabled={disabled} onToggle={() => void toggle()} />
      {error && (
        <div className="settings-actions settings-error" role="alert">
          {error}
          {enabled === null && <button type="button" className="button button-small" onClick={() => {
            setError("");
            retry(attempt + 1);
          }}>重新讀取</button>}
        </div>
      )}
      {enabled !== null && (wake || enabled) && (
        <div className="field">
          {enabled && <p className="setting-note">停頓 1.2 秒就結束{direct ? "錄音" : "聽寫"}。6 秒內沒開口會自動取消，也可以按 Esc 取消。</p>}
          {direct ? <p className="setting-note">只將新錄的下一句送給主機 Omni。待機錄音和快速對話裡的草稿都留在本機。</p> : <>
            <p className="setting-note">只有喚醒後新錄的這句話會送到主機聽寫，待機錄音留在本機。</p>
            <p className="setting-note">自動聽寫完成後，若已連線且輸入框空白，就會送出文字。已有草稿時只會附加文字，不會自動送出。</p>
          </>}
        </div>
      )}
    </>
  );
}

export function WakeOptions() {
  const { wakeAliases, wakeFeedback, wakeReply, language } = useAudio();
  const [aliases, setAliases] = useState(() => wakeAliases.join("、"));
  const [example, setExample] = useState("");
  const [saved, setSaved] = useState(false);
  const hearing = useHearing(state => state.phase !== "idle");
  const speaking = useSpeech(state => !!state.turnId);
  const active = useWake(state => state.active);
  const { enrolled, training, count, notice } = useWakeTraining();
  useEffect(() => cancelTraining, []);
  const { names, error } = parseWakeAliases(aliases.replaceAll("、", "，"));
  const voice = wakeFeedback === "voice" || wakeFeedback === "character";

  return (
    <div className="rows">
      <div className="setting-row">
        <label className="field">
          <span className="field-label">喚醒回應</span>
          <select className="input" value={wakeFeedback === "character" ? "voice" : wakeFeedback} onChange={event =>
            audioOptions({ wakeFeedback: event.target.value as typeof wakeFeedback })}>
            <option value="voice">主機 Qwen 語音</option>
            <option value="tone">短提示音</option>
            <option value="silent">只顯示文字</option>
          </select>
        </label>
        {wakeFeedback !== "silent" && <button type="button" className="button button-small"
          disabled={training || hearing || speaking} onClick={previewWake}>試聽回應</button>}
      </div>
      <div className="setting-row">
        <div className="field">
          <label className="field">
            <span className="field-label">快速對話的招呼</span>
            <select className="input" value={wakeReply} onChange={event =>
              audioOptions({ wakeReply: Number(event.target.value) })}>
              <option value={-1}>輪替使用，不連續重複</option>
              {wakeReplies.map((reply, i) => <option value={i} key={reply}>
                {language === "ja" ? japaneseWakeReplies[i] + " · " + reply : reply}
              </option>)}
            </select>
          </label>
          {voice && <p className="setting-note">只將固定招呼文字送到主機朗讀，跟隨朗讀語言。無法朗讀時改播提示音。</p>}
        </div>
      </div>
      <WakeDictation />
      <div className="setting-row">
        <div className="field">
          <h3 className="field-label">個人喚醒語音範本（選用，實驗功能）{enrolled && " · 已建立"}</h3>
          <p className="setting-note">請選「Hey Loki」或「喂，洛奇」其中一句。開始後，用相同的發音說 3 次，每次間隔約 1 秒，不用按住麥克風。</p>
          <p className="setting-note">3 個樣本的聲學特徵只存在這台電腦，不保留錄音。範本可隨時刪除，不能用來驗證身分。</p>
          <div className="settings-actions">
            {training ? (
              <button type="button" className="button button-small" onClick={() => cancelTraining()}>取消訓練</button>
            ) : (
              <>
                <button type="button" className="button button-small" disabled={!active || hearing || speaking}
                  onClick={() => beginTraining()}>{enrolled ? "重新訓練" : "開始訓練"}</button>
                {enrolled && <button type="button" className="button button-small"
                  onClick={() => eraseTraining()}>刪除範本</button>}
                {!active ? <span className="setting-note">請先開啟「喂 Loki」，等候本機開始聆聽。</span>
                  : (hearing || speaking) && <span className="setting-note">請等聽寫或朗讀結束後再開始。</span>}
              </>
            )}
          </div>
          {(training || notice) && (
            <div className="settings-actions setting-note" role="status">
              {training && <span>已收集 {count}/3 次</span>}
              {notice && <span>{notice}</span>}
            </div>
          )}
        </div>
      </div>
      <details className="wake-aliases">
        <summary>中文同音與自訂別名 · {wakeNames.length} 種名字寫法</summary>
        <p className="setting-note">{wakeNames.join("、")}</p>
        <p className="setting-note">名字前加「喂」、「嘿」、「嗨」或 Hey，也接受「快樂 Key」、「Hello Key」。</p>
        <p className="setting-note">可以連續喊出完整的喚醒詞，例如「嘿 Loki，嘿 Loki」。發音相近但辨識結果不確定時，請在 4 秒內再喊一次。</p>
        <p className="field-label">常見誤聽 · {wakeMishearings.length} 句完整比對</p>
        <p className="setting-note">{wakeMishearings.join("、")}</p>
        <label className="field">
          <span className="field-label">自訂別名 · 最多 12 個</span>
          <textarea className="input" value={aliases} maxLength={260} rows={2}
            placeholder="只填名字，用逗號或換行分隔" onChange={event => {
              setAliases(event.target.value);
              setSaved(false);
            }} />
        </label>
        {error && <p className="settings-error" role="alert">{error}</p>}
        <div className="settings-actions">
          <button type="button" className="button button-small" disabled={!!error} onClick={() => {
            audioOptions({ wakeAliases: names });
            setAliases(names.join("、"));
            setSaved(true);
          }}>儲存別名</button>
          {saved && <span className="setting-note" role="status">{names.length ? "已在這台電腦套用" : "已恢復內建名單"}</span>}
        </div>
        <label className="field">
          <span className="field-label">測試辨識文字</span>
          <input className="input" value={example} maxLength={192} placeholder="嘿，洛奇！"
            onChange={event => setExample(event.target.value)} />
        </label>
        <p className="setting-note" aria-live="polite">
          {example && !error && matchNotes[wakeMatch(example, names)]}
          使用上方名單預覽，這裡不開啟麥克風或快速對話。
        </p>
      </details>
    </div>
  );
}
