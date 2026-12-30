import { useReplay, eraseReplay } from "../../state/hearing";
import { useDirectOmni } from "../../state/store";
import { synthesisMs } from "../../state/speech";
import { useEffect, useState } from "react";
import { audioOptions, useAudio } from "../../state/audioOptions";
import { MISSING_EAR, retryWake, useWake } from "../../state/wake";
import { useHelpers } from "../../state/helpers";
import { LocalHearingDownload } from "./HelperInstall";
import { SwitchRow } from "./SwitchRow";
import { WakeOptions } from "./WakeOptions";

export function DeviceAudio({ microphone = false, hasInstaller = false }: { microphone?: boolean; hasInstaller?: boolean }) {
  const recent = useReplay();
  const direct = useDirectOmni();
  const [recording, setRecording] = useState("");
  const [bench, setBench] = useState("");
  useEffect(() => {
    setRecording("");
    if (!microphone || !recent.clip) return;
    const url = URL.createObjectURL(recent.clip);
    setRecording(url);
    return () => URL.revokeObjectURL(url);
  }, [microphone, recent.clip]);
  const audio = useAudio();
  const { status, paused } = useWake();
  const ready = useHelpers((state) => state.hearing?.installed === true);
  const [devices, setDevices] = useState<MediaDeviceInfo[]>([]);
  const [issue, setIssue] = useState("");
  useEffect(() => {
    const refresh = () => {
      void navigator.mediaDevices?.enumerateDevices().then(setDevices).catch((e) => setIssue(String(e)));
    };
    refresh();
    navigator.mediaDevices?.addEventListener?.("devicechange", refresh);
    return () => {
      navigator.mediaDevices?.removeEventListener?.("devicechange", refresh);
    };
  }, []);
  const key = microphone ? "input" : "output";
  const available = devices.filter((device) => device.kind === (microphone ? "audioinput" : "audiooutput") && device.deviceId);
  return (
    <div className="settings-form">
      <label className="field">
        <span className="field-label">{microphone ? "錄音裝置" : "朗讀輸出裝置"}</span>
        <select className="input" value={audio[key]} onChange={(event) => audioOptions({ [key]: event.target.value })}>
          <option value="">系統預設</option>
          {available.map((device, index) => (
            <option key={device.deviceId} value={device.deviceId}>{device.label || "裝置 " + (index + 1)}</option>
          ))}
        </select>
      </label>
      {microphone ? (
        <>
          <label className="field">
            <span className="field-label">這個輸入的來源（手動標記）</span>
            <select className="input" value={audio.source}
              onChange={(e) => audioOptions({ source: e.target.value as typeof audio.source })}>
              {["麥克風", "Discord", "媒體", "系統音訊"].map((name) => <option key={name}>{name}</option>)}
            </select>
          </label>
          {!direct && <SwitchRow name="保留最近一段聽寫供核對" note="只暫存手動錄音的最後 20 秒，30 秒後從本機記憶體清除。"
            isOn={audio.replay} isDisabled={false} onToggle={() => {
              eraseReplay();
              audioOptions({ replay: !audio.replay });
            }} />}
          {recording && (
            <div className="field">
              <span className="setting-note">{recent.source} · {recent.text || "尚未辨識出文字"}</span>
              <audio controls src={recording} />
              <button type="button" className="button" onClick={eraseReplay}>清除錄音</button>
            </div>
          )}
          <p className="setting-note">選擇虛擬音訊裝置可接收串流。來源標籤只標記錄音，不做聲紋比對。</p>
          <SwitchRow name="喂 Loki" note="說「喂，洛奇！」或「嘿 Loki」後稍停一下。待機時只在本機辨識喚醒詞，錄音不會上傳。"
            isOn={audio.wake} isDisabled={!ready && !audio.wake} onToggle={() => audioOptions({ wake: !audio.wake })} />
          {!hasInstaller && <LocalHearingDownload />}
          {status && !(ready && status.includes(MISSING_EAR)) && <p role="status" className="setting-note">{status}</p>}
          {audio.wake && paused && ready && (
            <button type="button" className="button button-small" onClick={retryWake}>重新啟動語音喚醒</button>
          )}
          <WakeOptions />
          <p className="setting-note">{direct ? "直接傳給 Omni 的錄音不會保留供回放。" : "手動聽寫的操作不變，仍可使用麥克風按鈕或按住快捷鍵說話。"}</p>
          <label className="field">
            <span className="field-label">語音偵測門檻 · {Math.round(audio.threshold * 1000) / 10}%</span>
            <input type="range" min="0.005" max="0.12" step="0.005" value={audio.threshold}
              onChange={(e) => audioOptions({ threshold: Number(e.target.value) })} />
          </label>
        </>
      ) : (
        <>
          <label className="field">
            <span className="field-label">語氣</span>
            <select className="input" value={audio.mood} onChange={(e) => audioOptions({ mood: e.target.value as typeof audio.mood })}>
              <option value="normal">自然</option><option value="bright">輕快</option>
              <option value="calm">沉穩</option><option value="emphatic">強調</option>
            </select>
          </label>
          {(["rate", "volume", "pitch"] as const).map((key) => (
            <label className="field" key={key}>
              <span className="field-label">{{ rate: "語速", volume: "音量", pitch: "音高" }[key]} · {Math.round(audio[key] * 100)}%</span>
              <input type="range" min={key === "volume" ? 0 : 0.5} max={key === "volume" ? 1 : 2} step="0.05"
                value={audio[key]} onChange={(e) => audioOptions({ [key]: Number(e.target.value) })} />
            </label>
          ))}
          <p className="setting-note">調整模型朗讀的音高時，語速也會跟著改變。可用 /rate、/volume、/stop。</p>
          <button type="button" className="button" onClick={() => {
            const sorted = [...synthesisMs].sort((a, b) => a - b);
            const middle = sorted[Math.floor(sorted.length / 2)];
            setBench(middle === undefined ? "請先朗讀一段文字" :
              "最近 " + sorted.length + " 句 · 首句 " + synthesisMs[0] + " ms · 中位數 " + middle + " ms · 最慢 " + sorted.at(-1) + " ms");
          }}>{direct ? "查看主機語音傳輸往返時間" : "查看主機合成往返時間"}</button>
          {bench && <p className="setting-note">{bench}</p>}
        </>
      )}
      {issue && <p className="settings-error" role="alert">{issue}</p>}
    </div>
  );
}
