import { type ChangeEvent, useState } from "react";
import {
  type Colors,
  contrast,
  importSheet,
  saveTheme,
  type Theme,
  type ThemeDraft,
} from "../../lib/theme";
import { CopyButton } from "../../ui/CopyButton";
import { Icon } from "../../ui/Icon";

const READABLE = 7;
const START: Colors = {
  light: { accent: "#4fb39a", ground: "#ffffff", ink: "#0b0d10" },
  dark: { accent: "#4fb39a", ground: "#0d0f12", ink: "#f3f4f6" },
};

const draftOf = (theme: Theme | null): ThemeDraft => ({
  id: theme?.id ?? null,
  name: theme?.name ?? "",
  appearance: theme?.appearance ?? "",
  voice: theme?.voice ?? "",
  personality: theme?.personality ?? "",
  colors: theme?.colors ?? START,
});

interface Props {
  theme: Theme | null;
  onSaved(theme: Theme, isFinished: boolean): Promise<void>;
  onDelete(id: string): Promise<void>;
  onClose(): void;
}

export function ThemeEditor({ theme, onSaved, onDelete, onClose }: Props) {
  const [draft, setDraft] = useState(() => draftOf(theme));
  const [isBusy, setBusy] = useState(false);
  const [isDeleting, setDeleting] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const { light, dark } = draft.colors;
  const isReadable = [light, dark].every(({ ground, ink }) => contrast(ground, ink) >= READABLE);

  const edit = (change: Partial<ThemeDraft>) => setDraft((known) => ({ ...known, ...change }));
  const paint = (inLight: Partial<Colors["light"]>, inDark: Partial<Colors["dark"]>) =>
    edit({ colors: { light: { ...light, ...inLight }, dark: { ...dark, ...inDark } } });

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setProblem(null);
    try {
      await action();
    } catch (error) {
      setProblem(String(error));
    } finally {
      setBusy(false);
    }
  };

  const pickPicture = (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (!file) return;
    void run(async () => {
      const saved = await saveTheme(draft);
      // Trying again after a picture that did not work changes this same theme.
      edit({ id: saved.id });
      await onSaved(await importSheet(saved.id, await file.arrayBuffer()), false);
    });
  };

  return (
    <form
      className="settings-section theme-editor"
      onSubmit={(event) => {
        event.preventDefault();
        void run(async () => onSaved(await saveTheme(draft), theme !== null));
      }}
    >
      <h3 className="settings-heading">{theme ? `編輯「${theme.name}」` : "新增主題"}</h3>
      <label className="field">
        <span className="field-label">名稱</span>
        <input
          className="input"
          value={draft.name}
          maxLength={24}
          onChange={(event) => edit({ name: event.target.value })}
        />
      </label>
      <fieldset className="swatches">
        <legend className="field-label">顏色</legend>
        <Swatch
          label="主色"
          value={light.accent}
          onChange={(accent) => paint({ accent }, { accent })}
        />
        <Swatch label="淺色背景" value={light.ground} onChange={(ground) => paint({ ground }, {})} />
        <Swatch label="深色背景" value={dark.ground} onChange={(ground) => paint({}, { ground })} />
      </fieldset>
      {!isReadable && <p className="settings-error">背景與文字太接近，不容易閱讀</p>}
      <TextArea
        label="個性"
        value={draft.personality}
        placeholder="你叫小栗，是一隻愛整理東西的松鼠。說話簡短、溫和。"
        rows={4}
        onChange={(personality) => edit({ personality })}
      />
      <TextArea
        label="聲音"
        value={draft.voice}
        placeholder="溫柔的女聲，台灣口音，語速稍慢"
        rows={2}
        onChange={(voice) => edit({ voice })}
      />
      <TextArea
        label="角色外觀"
        value={draft.appearance}
        placeholder="a small round squirrel with a big striped tail"
        rows={3}
        onChange={(appearance) => edit({ appearance })}
      />
      {theme && <Drawing theme={theme} isBusy={isBusy} onPick={pickPicture} />}
      <div className="settings-actions">
        <button
          type="submit"
          className="button button-key"
          disabled={isBusy || !draft.name.trim() || !isReadable}
        >
          {isBusy ? "儲存中…" : "儲存"}
        </button>
        <button type="button" className="button" onClick={onClose}>
          返回
        </button>
        {theme && (
          <button
            type="button"
            className={`button push ${isDeleting ? "button-danger" : ""}`}
            disabled={isBusy}
            onBlur={() => setDeleting(false)}
            onClick={() => (isDeleting ? void run(() => onDelete(theme.id)) : setDeleting(true))}
          >
            {isDeleting ? "確定刪除" : "刪除主題"}
          </button>
        )}
      </div>
      {problem && (
        <p className="settings-error" role="alert">
          {problem}
        </p>
      )}
    </form>
  );
}

function Drawing({
  theme,
  isBusy,
  onPick,
}: {
  theme: Theme;
  isBusy: boolean;
  onPick(event: ChangeEvent<HTMLInputElement>): void;
}) {
  return (
    <div className="token">
      <p className="setting-name">角色圖</p>
      <p className="setting-note">把提示詞貼到圖片產生工具，再匯入產生的圖</p>
      <pre className="prompt data">{theme.avatar_prompt}</pre>
      <div className="settings-actions">
        <CopyButton label="複製提示詞" text={theme.avatar_prompt} />
        <label className="button button-small file" aria-disabled={isBusy}>
          <Icon name="picture" size={15} />
          匯入圖片
          <input
            type="file"
            className="visually-hidden"
            accept="image/png,image/jpeg,image/webp"
            disabled={isBusy}
            onChange={onPick}
          />
        </label>
      </div>
    </div>
  );
}

interface FieldProps {
  label: string;
  value: string;
  onChange(value: string): void;
}

function Swatch({ label, value, onChange }: FieldProps) {
  return (
    <label className="swatch">
      <input type="color" value={value} onChange={(event) => onChange(event.target.value)} />
      {label}
    </label>
  );
}

function TextArea({
  label,
  value,
  onChange,
  ...rest
}: FieldProps & { placeholder: string; rows: number }) {
  return (
    <label className="field">
      <span className="field-label">{label}</span>
      <textarea
        className="input area"
        value={value}
        onChange={(event) => onChange(event.target.value)}
        {...rest}
      />
    </label>
  );
}
