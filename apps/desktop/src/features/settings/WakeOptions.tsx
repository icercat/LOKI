import { useEffect, useState } from "react";
import { wakeReplies } from "../../lib/wakeReplies";
import { audioOptions, useAudio } from "../../state/audioOptions";
import { useHearing } from "../../state/hearing";
import { useSpeech } from "../../state/speech";
import { previewWake, useWake } from "../../state/wake";
import { parseWakeAliases, wakeMatch, wakeMishearings, wakeNames } from "../../state/wakePhrases";
import { useWakeTraining, beginTraining, cancelTraining, eraseTraining } from "../../state/wakeTraining";

const matchNotes = {
  sure: "會喚醒。 ",
  maybe: "4 秒內再喊一次，確認後才會喚醒。 ",
  none: "不會喚醒。 ",
};

export function WakeOptions() {
  const { wakeAliases, wakeFeedback, wakeReply } = useAudio();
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
          <select className="input" value={wakeFeedback} onChange={event =>
            audioOptions({ wakeFeedback: event.target.value as typeof wakeFeedback })}>
            <option value="voice">本機系統語音</option>
            <option value="character">內建角色語音</option>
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
              {wakeReplies.map((reply, i) => <option value={i} key={reply}>{reply}</option>)}
            </select>
          </label>
          {voice && <p className="setting-note">{wakeFeedback === "character" &&
            "使用內建朗讀時會套用角色聲音。未啟用或已選擇優先使用系統語音時，改用系統語音。"}找不到本機中文系統語音時改播提示音。</p>}
          <p className="setting-note">喚醒只開啟輸入框，不會接著錄音或送出訊息。要說話時請按住麥克風。</p>
        </div>
      </div>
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
