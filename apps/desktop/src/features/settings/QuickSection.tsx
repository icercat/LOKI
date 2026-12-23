import { type KeyboardEvent, useState } from "react";
import { acceleratorFrom, DEFAULT_SHORTCUT, IS_MAC } from "../../lib/accelerator";
import { setShortcut } from "../../lib/platform";
import { useTheme } from "../../lib/theme";
import { Icon } from "../../ui/Icon";
import { Keys } from "../../ui/Keys";

/** The keys that bring up the small window from anywhere. */
interface Props {
  saved: string;
  /** Why the saved shortcut does nothing right now. */
  savedProblem: string | null;
  onSaved(): void;
}

export function QuickSection({ saved, savedProblem, onSaved }: Props) {
  const name = useTheme((state) => state.theme.name);
  const [shortcut, setShown] = useState(saved);
  const [isRecording, setRecording] = useState(false);
  const [problem, setProblem] = useState<string | null>(savedProblem);

  const save = async (next: string) => {
    setProblem(null);
    try {
      setShown(await setShortcut(next));
    } catch (error) {
      setProblem(String(error));
    }
    onSaved();
  };

  const record = (event: KeyboardEvent) => {
    if (!isRecording || event.key === "Tab") return;
    // Nothing typed while recording reaches the app's own shortcuts or closes the dialog.
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Escape") return setRecording(false);
    const next = acceleratorFrom(event, IS_MAC);
    if (!next) return;
    setRecording(false);
    void save(next);
  };

  return (
    <section className="settings-section" aria-labelledby="quick-heading">
      <h3 className="settings-heading" id="quick-heading">
        快速對話
      </h3>
      <p className="setting-note">在任何程式裡按快捷鍵，直接問 {name}</p>
      <div className="shortcut">
        {isRecording ? (
          <span className="shortcut-wait">按下要用的組合鍵，Esc 取消</span>
        ) : shortcut ? (
          <Keys shortcut={shortcut} />
        ) : (
          <span className="shortcut-wait">快捷鍵已關閉</span>
        )}
      </div>
      <div className="settings-actions">
        <button
          type="button"
          className="button button-key"
          aria-pressed={isRecording}
          onClick={() => setRecording((known) => !known)}
          onKeyDown={record}
          onBlur={() => setRecording(false)}
        >
          <Icon name="keys" size={16} />
          {isRecording ? "取消錄製" : "錄製快捷鍵"}
        </button>
        {shortcut ? (
          <button type="button" className="button" onClick={() => void save("")}>
            關閉快捷鍵
          </button>
        ) : (
          <button type="button" className="button" onClick={() => void save(DEFAULT_SHORTCUT)}>
            使用預設
          </button>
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
