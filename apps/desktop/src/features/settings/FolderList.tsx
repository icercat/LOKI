import { useId } from "react";
import { pickFolder, type Session } from "../../lib/platform";
import { Icon } from "../../ui/Icon";
import type { useApply } from "./useApply";

interface Props {
  name: string;
  note: string;
  /** What does not work without any folder. */
  missing: string | null;
  folders: readonly string[];
  isBusy: boolean;
  apply: ReturnType<typeof useApply>["apply"];
  onChange(folders: string[]): Promise<Session>;
}

/** Folders the user opened to Loki. */
export function FolderList(props: Props) {
  const { name, note, missing, folders, isBusy, apply, onChange } = props;
  const id = useId();
  const add = async () => {
    const folder = await pickFolder();
    return folder && !folders.includes(folder) ? onChange([...folders, folder]) : null;
  };
  return (
    <section className="settings-section" aria-labelledby={id}>
      <div className="settings-headline">
        <h3 className="settings-heading" id={id}>
          {name}
        </h3>
        <button
          type="button"
          className="button button-small"
          disabled={isBusy}
          onClick={() => void apply(add)}
        >
          <Icon name="add" size={16} />
          加入資料夾
        </button>
      </div>
      <p className="setting-note">{note}</p>
      {missing && folders.length === 0 && <p className="settings-error">{missing}</p>}
      {folders.length > 0 && (
        <ul className="rows">
          {folders.map((folder) => (
            <li key={folder} className="setting-row">
              <p className="setting-path data">{folder}</p>
              <button
                type="button"
                className="icon-button"
                aria-label={`移除資料夾：${folder}`}
                title="移除"
                disabled={isBusy}
                onClick={() => void apply(() => onChange(folders.filter((item) => item !== folder)))}
              >
                <Icon name="close" size={16} />
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
