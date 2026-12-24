import { useRemoteForms } from "./HostForms";
import { useState } from "react";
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
  const remote = useRemoteForms();
  const [path, setPath] = useState("");
  const add = async () => {
    const folder = remote ? path.trim() : await pickFolder();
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
          disabled={isBusy || (!!remote && (!path.trim() || folders.includes(path.trim())))}
          onClick={() => void apply(add).then((ok) => { if (ok) setPath(""); })}
        >
          <Icon name="add" size={16} />
          加入資料夾
        </button>
      </div>
      {remote && (
        <label className="field">
          <span className="field-label">伺服器上的資料夾完整路徑</span>
          <input className="input data" value={path} placeholder={String.raw`D:\Projects 或 /home/loki/projects`}
            disabled={isBusy} onChange={(event) => setPath(event.target.value)} />
          <span className="field-note">請填入伺服器已有的目錄。資料會留在伺服器上，設定會影響所有裝置。</span>
        </label>
      )}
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
