import { invoke } from "@tauri-apps/api/core";
import { type CSSProperties, useCallback, useEffect, useState } from "react";
import { dailyPortrait } from "../../avatar/formArt";
import { setShapeShifting, useShapeShifting } from "../../avatar/shapeShift";
import { type AvatarSettings, type Session, isDesktop, previewPrank } from "../../lib/platform";
import {
  type Character,
  chooseTheme,
  deleteTheme,
  listThemes,
  loadCharacter,
  type Theme,
  useTheme,
} from "../../lib/theme";
import { Icon } from "../../ui/Icon";
import { Slider } from "../../ui/Slider";
import { Sprite } from "../../ui/Sprite";
import { PetMaker } from "./PetMaker";
import { CharacterMotion } from "./CharacterMotion";
import { ObsSection } from "./ObsSection";
import { PromptSyncSection } from "./PromptSyncSection";
import { ShapeOptions } from "./ShapeOptions";
import { SwitchRow } from "./SwitchRow";
import { ThemeEditor } from "./ThemeEditor";
import { useApply } from "./useApply";

const SIZES = { min: 100, max: 280, step: 10 };

interface Props {
  avatar: AvatarSettings;
  saveAvatar(avatar: AvatarSettings): Promise<void>;
  onApplied(session: Session): void;
}

export function ThemeSection({ avatar, saveAvatar, onApplied }: Props) {
  const current = useTheme((state) => state.theme);
  const [themes, setThemes] = useState<readonly Theme[]>([]);
  const [editing, setEditing] = useState<Theme | "new" | null>(null);
  const { apply, isApplying, problem } = useApply(onApplied);

  const refresh = useCallback(async () => setThemes(await listThemes()), []);
  useEffect(() => void refresh().catch(() => undefined), [refresh]);

  if (editing) {
    return (
      <ThemeEditor
        key={editing === "new" ? "new" : editing.id}
        theme={editing === "new" ? null : editing}
        onSaved={async (saved, isFinished) => {
          await refresh();
          // Applies the change when it is in use, or was just made.
          if (editing === "new" || saved.id === current.id) await apply(() => chooseTheme(saved.id));
          setEditing(isFinished ? null : saved);
        }}
        onDelete={async (id) => {
          if (await apply(() => deleteTheme(id))) {
            await refresh();
            setEditing(null);
          }
        }}
        onClose={() => setEditing(null)}
      />
    );
  }

  return (
    <>
      <section className="settings-section" aria-labelledby="theme-heading">
        <h3 className="settings-heading" id="theme-heading">
          主題
        </h3>
        <p className="setting-note">選擇日常角色，桌面、系統匣和已啟用的 OBS 角色來源會一起切換。變身只會暫時改變桌面造型。</p>
        <div className="themes" role="radiogroup" aria-label="主題">
          {themes.map((theme) => (
            <div key={theme.id} className="theme">
              <button
                type="button"
                className="theme-card"
                role="radio"
                aria-checked={theme.id === current.id}
                aria-label={theme.name}
                disabled={isApplying}
                onClick={() => {
                  if (theme.id !== current.id) void apply(() => chooseTheme(theme.id));
                }}
              >
                <Preview theme={theme} />
                {theme.id === "loki-classic" && (
                  <span className="setting-note">thanks for the tokens from SUKO</span>
                )}
                <span className="theme-name">
                  {theme.name}
                  {theme.id === current.id && <Icon name="check" size={16} />}
                </span>
              </button>
              {!theme.built_in && (
                <button
                  type="button"
                  className="button button-small theme-edit"
                  onClick={() => setEditing(theme)}
                >
                  編輯
                </button>
              )}
            </div>
          ))}
          <button type="button" className="theme-card is-new" onClick={() => setEditing("new")}>
            <Icon name="add" size={22} />
            新增主題
          </button>
        </div>
        {problem && (
          <p className="settings-error" role="alert">
            {problem}
          </p>
        )}
      </section>
      <PromptSyncSection />
      <section className="settings-section" aria-labelledby="pet-heading">
        <h3 className="settings-heading" id="pet-heading">
          畫一個自己的角色
        </h3>
        <PetMaker onUsed={() => void refresh().catch(() => undefined)} />
      </section>
      <AvatarSettingsRows avatar={avatar} saveAvatar={saveAvatar} />
      {isDesktop && <ObsSection />}
    </>
  );
}

function Preview({ theme }: { theme: Theme }) {
  const portrait = theme.built_in ? dailyPortrait(theme.id) : undefined;
  const [character, setCharacter] = useState<Character | null>(null);
  useEffect(() => {
    if (portrait) return;
    let isOver = false;
    loadCharacter(theme.id).then(
      (loaded) => !isOver && setCharacter(loaded),
      () => undefined,
    );
    return () => {
      isOver = true;
    };
  }, [theme, portrait]);
  const { light } = theme.colors;
  const style = { "--shown-ground": light.ground, "--shown-accent": light.accent } as CSSProperties;
  return (
    <span className="theme-preview" style={style}>
      {portrait ? <img src={portrait} height={84} alt="" draggable={false} /> :
        character && <Sprite character={character} action="idle" height={84} />}
    </span>
  );
}

function AvatarSettingsRows({ avatar, saveAvatar }: Pick<Props, "avatar" | "saveAvatar">) {
  // Only send the screen preference from its own switch. The pet menu can
  // change it independently while another control is being adjusted.
  const { single_screen: singleScreen = true, ...otherSettings } = avatar;
  const shapeShifting = useShapeShifting();
  const [problem, setProblem] = useState<string | null>(null);
  const change = async (patch: Partial<AvatarSettings>) => {
    setProblem(null);
    try {
      await saveAvatar({ ...otherSettings, ...patch });
    } catch (error) {
      setProblem(String(error));
    }
  };
  return (
    <section className="settings-section" aria-labelledby="avatar-heading">
      <h3 className="settings-heading" id="avatar-heading">
        桌面角色
      </h3>
      <div className="rows">
        <div className="setting-row">
          <p className="setting-name" id="avatar-shown">
            顯示在桌面上
          </p>
          <button
            type="button"
            className="switch"
            role="switch"
            aria-checked={avatar.shown}
            aria-labelledby="avatar-shown"
            onClick={() => void change({ shown: !avatar.shown })}
          />
        </div>
        <CharacterMotion />
        <SwitchRow
          name="變幻莫測"
          note="桌面角色會在待機、散步或鬥嘴時短暫變身，再恢復日常造型。只適用於內建主題，不影響 OBS。"
          isOn={shapeShifting}
          isDisabled={false}
          onToggle={() => {
            try {
              setShapeShifting(!shapeShifting);
              setProblem(null);
            } catch {
              setProblem("無法儲存本機變身偏好。");
            }
          }}
        />
        {shapeShifting && <ShapeOptions shown={avatar.shown} onProblem={setProblem} />}
        {avatar.shown && (
          <div className="setting-row">
            <p className="setting-name" id="avatar-roams">
              四處走動
            </p>
            <button
              type="button"
              className="switch"
              role="switch"
              aria-checked={avatar.roams}
              aria-labelledby="avatar-roams"
              onClick={() => void change({ roams: !avatar.roams })}
            />
          </div>
        )}
        {avatar.shown && (
          <SwitchRow
            name="只在目前螢幕走動"
            note="開啟時仍可手動拖到另一個螢幕，之後只在那裡走動。關閉後可走到相鄰螢幕。"
            isOn={singleScreen}
            isDisabled={false}
            onToggle={() => void change({ single_screen: !singleScreen })}
          />
        )}
        {avatar.shown && (
          <div className="setting-row">
            <div>
              <p className="setting-name" id="avatar-bounded">限制在螢幕內</p>
              <p className="setting-note">避免角色和對話泡泡超出螢幕工作區邊緣。跨螢幕走動由上方選項控制。</p>
            </div>
            <button
              type="button"
              className="switch"
              role="switch"
              aria-checked={avatar.bounded ?? true}
              aria-labelledby="avatar-bounded"
              onClick={() => void change({ bounded: !(avatar.bounded ?? true) })}
            />
          </div>
        )}
        {avatar.shown && (
          <div className="setting-row">
            <div>
              <p className="setting-name" id="avatar-pranks">惡作劇影像</p>
              <p className="setting-note">Loki 主動搭話時，偶爾讓角色所在的整個螢幕反色 2 秒。使用本機快照，滑鼠可穿透。</p>
              {avatar.pranks && (
                <button type="button" className="button button-small"
                  onClick={() => void previewPrank().catch((error) => setProblem(String(error)))}>
                  試玩反色
                </button>
              )}
            </div>
            <button type="button" className="switch" role="switch"
              aria-checked={!!avatar.pranks} aria-labelledby="avatar-pranks"
              onClick={() => void change({ pranks: !avatar.pranks })} />
          </div>
        )}
        {avatar.shown && (
          <div className="setting-row">
            <div>
              <p className="setting-name">滑鼠穿透</p>
              <p className="setting-note">使用系統匣的「恢復角色互動」可重新拖曳與點擊。</p>
            </div>
            {[true, false].map((enabled) => (
              <button type="button" key={String(enabled)} className="button button-small"
                onClick={() => void invoke("avatar_passthrough", { enabled }).catch((e) => setProblem(String(e)))}>
                {enabled ? "穿透" : "互動"}
              </button>
            ))}
          </div>
        )}
        {avatar.shown && (
          <label className="setting-row">
            <span className="setting-name">大小</span>
            <Slider
              {...SIZES}
              value={avatar.size}
              onChange={(event) => void change({ size: Number(event.target.value) })}
            />
          </label>
        )}
      </div>
      {problem && (
        <p className="settings-error" role="alert">
          {problem}
        </p>
      )}
    </section>
  );
}
