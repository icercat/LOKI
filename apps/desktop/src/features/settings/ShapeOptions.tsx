import { useEffect, useId, useRef, useState } from "react";
import classic from "../../../src-tauri/themes/classic/sheet.png";
import fox from "../../../src-tauri/themes/loki/sheet-complete.png";
import { formArt } from "../../avatar/formArt";
import {
  FORMS, FORM_NAMES, type Form, PACES, idleForms, setShapeOptions, setShapePace, useShapeOptions, useShapePace,
} from "../../avatar/shapeShift";
import { previewShift, RETURN_MS } from "../../avatar/useIdleShift";
import { usePrivacy } from "../../state/privacy";
import { Segments } from "../../ui/Segments";
import { useTheme } from "../../lib/theme";
import { useCharacterMotion } from "../../ui/motion";
import "./shapeOptions.css";

const roles: Record<Form, string> = {
  ball: "幫腔", dragon: "幫腔", peek: "看戲", owl: "看戲", fox: "吐槽", rabbit: "吐槽",
};

// Only show the first pose of the existing sheets. Previewing a form must
// never load a different theme, play a gesture or ask the Server for assets.
function Thumbnail({ form }: { form: Form }) {
  const art = formArt[form];
  return (
    <span aria-hidden="true" className="shape-thumbnail">
      {form === "peek" && (
        <span className="shape-tail"><img src={fox} alt="" draggable={false} /></span>
      )}
      {art ? <img className="shape-art" src={art} alt="" draggable={false} /> :
        <img className="shape-sheet" src={form === "fox" ? fox : classic} alt="" draggable={false} />}
    </span>
  );
}

type Props = { shown: boolean; onProblem: (message: string | null) => void };

function PreviewButton({ reason }: { reason: string }) {
  const [status, setStatus] = useState<"waiting" | "shown" | "busy" | "failed" | null>(null);
  const cancel = useRef<(() => void) | undefined>(undefined);
  useEffect(() => () => cancel.current?.(), []);
  useEffect(() => {
    if (!status || status === "waiting") return;
    const timer = window.setTimeout(() => setStatus(null), RETURN_MS);
    return () => window.clearTimeout(timer);
  }, [status]);

  const feedback = {
    waiting: "正在等桌面角色換裝…",
    shown: "桌面角色已變身，約 6 秒後恢復。",
    busy: "角色正在忙，請等氣泡消失、結束操作後再試。",
    failed: "未收到變身確認，請確認桌面角色已開啟後再試。",
  };
  return (
    <div className="settings-actions">
      <button type="button" className="button button-small" disabled={!!reason || status === "waiting"}
        onClick={() => {
          setStatus("waiting");
          cancel.current = previewShift(setStatus);
        }}>立即變身</button>
      <span className="setting-note" role="status">{reason || (status && feedback[status])}</span>
    </div>
  );
}

export function ShapeOptions({ shown, onProblem }: Props) {
  const options = useShapeOptions();
  const { enabled, taunt } = options;
  const theme = useTheme(state => state.theme);
  const { still } = useCharacterMotion();
  const hint = useId();
  const pace = useShapePace();
  const paused = usePrivacy(state => state.paused);
  const reason = !shown ? "請先開啟「顯示在桌面上」。"
    : !theme.built_in ? "請先切回內建主題。"
    : still ? "目前已減少動畫。請開啟上方的角色動畫。"
    : paused ? "隱私暫停中，恢復後才能變身。"
    : !enabled.length ? "請至少開啟一款造型。"
    : !idleForms(options, theme.id).length ? "只開啟了日常造型，請再選一款不同的造型。"
    : "";
  const save = (next: typeof options) => {
    try {
      setShapeOptions(next);
      onProblem(null);
    } catch {
      onProblem("無法儲存這台電腦的造型偏好。");
    }
  };
  const automatic = enabled.filter(form => form === "fox" || form === "rabbit");
  return (
    <div className="setting-row shape-options" role="group" aria-label="變身造型">
      <span className="setting-name">平時變身頻率</span>
      <Segments role="radio" label="平時變身頻率" options={PACES} value={pace.value} onChange={value => {
        try {
          setShapePace(value);
          onProblem(null);
        } catch {
          onProblem("無法儲存本機變身頻率。");
        }
      }} />
      <p className="setting-note">{pace.note}{pace.value === "chat"
        ? "，也可以按「立即變身」試看。"
        : "。首次待機約 3 秒就會變身，忙碌時延後。只從下方已開啟的其他造型中挑選。"}</p>
      <PreviewButton key={JSON.stringify([pace.value, enabled, theme.id, reason])} reason={reason} />
      <div className="shape-grid">
        {FORMS.map(form => {
          const active = enabled.includes(form);
          return (
            <label className="shape-choice" key={form} data-off={!active || undefined}>
              <Thumbnail form={form} />
              <span className="shape-label">
                <span className="setting-name">{FORM_NAMES[form]}</span>
                <span className="setting-note">{roles[form]}</span>
              </span>
              <button type="button" role="switch" className="switch" aria-label={FORM_NAMES[form]}
                aria-checked={active} onClick={() => save({
                  enabled: active ? enabled.filter(other => other !== form) : [...enabled, form],
                  taunt,
                })} />
            </label>
          );
        })}
      </div>
      <label className="shape-taunt">
        <span className="setting-name">嘲諷用造型</span>
        <select className="input" value={taunt ?? ""} aria-describedby={hint} disabled={!enabled.length}
          onChange={event => save({
            enabled, taunt: enabled.find(form => form === event.currentTarget.value) ?? null,
          })}>
          <option value="">自動選擇</option>
          {enabled.map(form => <option key={form} value={form}>{FORM_NAMES[form]}</option>)}
        </select>
      </label>
      <p className="setting-note" id={hint}>
        {!enabled.length ? "所有造型都已關閉，Loki 會保持原樣。" :
          taunt ? "鬥嘴和看螢幕的「嘴我一下」會用這款造型。關閉這款後改回自動選擇。" :
          automatic.length ? "吐槽時從已開啟的吐槽造型中選擇，也可以指定其他造型。" :
          "目前沒有開啟吐槽造型。可指定其他已開啟的造型，或維持原樣。"}
      </p>
    </div>
  );
}
