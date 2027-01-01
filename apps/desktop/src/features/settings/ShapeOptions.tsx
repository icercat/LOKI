import { useId } from "react";
import classic from "../../../src-tauri/themes/classic/sheet.png";
import fox from "../../../src-tauri/themes/loki/sheet-complete.png";
import { formArt } from "../../avatar/formArt";
import { FORMS, FORM_NAMES, type Form, setShapeOptions, useShapeOptions } from "../../avatar/shapeShift";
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

export function ShapeOptions({ onProblem }: { onProblem: (message: string | null) => void }) {
  const options = useShapeOptions();
  const { enabled, taunt } = options;
  const theme = useTheme(state => state.theme);
  const { still } = useCharacterMotion();
  const hint = useId();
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
          taunt ? "鬥嘴時 Loki 會用這款造型反將你一軍。關閉這款造型就會改回自動選擇。" :
          automatic.length ? "吐槽時從已開啟的吐槽造型中選擇，也可以指定其他造型。" :
          "目前沒有開啟吐槽造型。可指定其他已開啟的造型，或維持原樣。"}
      </p>
      {(!theme.built_in || still) && (
        <p className="setting-note">{!theme.built_in ? "切回內建主題後才會變身。" :
          "目前已減少動畫。開啟上方的角色動畫即可顯示變身。"}</p>
      )}
    </div>
  );
}
