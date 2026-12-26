import { invoke } from "@tauri-apps/api/core";
import { type CSSProperties, useCallback, useEffect, useState } from "react";
import { type AvatarSettings, type Session, isDesktop, onAvatarChanged, previewPrank, setAvatar } from "../../lib/platform";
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
import { ObsSection } from "./ObsSection";
import { PromptSyncSection } from "./PromptSyncSection";
import { ThemeEditor } from "./ThemeEditor";
import { useApply } from "./useApply";

const SIZES = { min: 100, max: 280, step: 10 };

interface Props {
  avatar: AvatarSettings;
  onApplied(session: Session): void;
}

export function ThemeSection({ avatar, onApplied }: Props) {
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
      <AvatarSettingsRows saved={avatar} />
      {isDesktop && <ObsSection />}
    </>
  );
}

function Preview({ theme }: { theme: Theme }) {
  const [character, setCharacter] = useState<Character | null>(null);
  useEffect(() => {
    let isOver = false;
    loadCharacter(theme.id).then(
      (loaded) => !isOver && setCharacter(loaded),
      () => undefined,
    );
    return () => {
      isOver = true;
    };
  }, [theme]);
  const { light } = theme.colors;
  const style = { "--shown-ground": light.ground, "--shown-accent": light.accent } as CSSProperties;
  return (
    <span className="theme-preview" style={style}>
      {character && <Sprite character={character} action="idle" height={84} />}
    </span>
  );
}

function AvatarSettingsRows({ saved }: { saved: AvatarSettings }) {
  const [avatar, setShown] = useState(saved);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    if (!isDesktop) return;
    const subscription = onAvatarChanged(setShown);
    return () => { void subscription.then((stop) => stop()); };
  }, []);
  const change = async (next: AvatarSettings) => {
    setProblem(null);
    try {
      setShown(await setAvatar(next));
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
            onClick={() => void change({ ...avatar, shown: !avatar.shown })}
          />
        </div>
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
              onClick={() => void change({ ...avatar, roams: !avatar.roams })}
            />
          </div>
        )}
        {avatar.shown && (
          <div className="setting-row">
            <div>
              <p className="setting-name" id="avatar-bounded">限制在螢幕內</p>
              <p className="setting-note">走動或拖曳時，角色和對話泡泡會停在桌面邊緣。可拖到其他螢幕。</p>
            </div>
            <button
              type="button"
              className="switch"
              role="switch"
              aria-checked={avatar.bounded ?? true}
              aria-labelledby="avatar-bounded"
              onClick={() => void change({ ...avatar, bounded: !(avatar.bounded ?? true) })}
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
              onClick={() => void change({ ...avatar, pranks: !avatar.pranks })} />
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
              onChange={(event) => void change({ ...avatar, size: Number(event.target.value) })}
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
