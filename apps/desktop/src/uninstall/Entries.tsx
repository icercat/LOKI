import { Icon } from "../ui/Icon";
import type { Copy } from "./copy";

export interface Entry {
  id: number;
  kind: "local" | "models" | "web" | "token" | "folder" | "custom";
  path: string;
  blocked: string | null;
}

// Only these four kinds can ever participate in the bulk action.
export function isLokiData({ kind }: Entry) {
  return kind === "local" || kind === "models" || kind === "web" || kind === "token";
}

interface Props {
  copy: Copy;
  entries: Entry[];
  selected: Set<number>;
  busy: boolean;
  onChange?: (entries: Entry[], checked: boolean) => void;
}

export function Entries({ copy, entries, selected, busy, onChange }: Props) {
  const data = entries.filter(isLokiData);
  const available = data.filter((entry) => entry.blocked === null);
  const all = available.length > 0 && available.every((entry) => selected.has(entry.id));
  const folders = entries.filter((entry) => !isLokiData(entry));

  function row(entry: Entry) {
    const { kind, id, path, blocked } = entry;
    const details = (
      <span className="entry-details">
        <span className="entry-name">{copy.names[kind]}</span>
        <bdi dir="ltr" className={kind === "token" ? "entry-path" : "entry-path data"}>{path}</bdi>
        {kind === "local" && <span>{copy.includes}</span>}
        {kind === "custom" && <span>{copy.custom}</span>}
        {blocked !== null && <span className="entry-blocked">{blocked || copy.blocked}</span>}
      </span>
    );
    return (
      <li key={id}>
        {onChange ? (
          <label className="entry-row">
            <input
              type="checkbox"
              checked={selected.has(id)}
              disabled={busy || blocked !== null}
              aria-describedby={isLokiData(entry) ? undefined : "folder-warning"}
              onChange={(event) => onChange([entry], event.currentTarget.checked)}
            />
            {details}
          </label>
        ) : (
          <div className="entry-row">
            <Icon name={isLokiData(entry) ? "file" : "folder"} />
            {details}
          </div>
        )}
      </li>
    );
  }

  return (
    <>
      {data.length > 0 && (
        <section aria-labelledby="loki-data">
          <div className="entry-heading">
            <h2 id="loki-data">{copy.data}</h2>
            {onChange && (
              <button
                className="button button-small"
                disabled={busy || available.length === 0}
                onClick={() => onChange(available, !all)}
              >
                {all ? copy.clear : copy.select}
              </button>
            )}
          </div>
          <ul className="entry-list">{data.map(row)}</ul>
        </section>
      )}
      {folders.length > 0 && (
        <section aria-labelledby="external-folders">
          <h2 id="external-folders">{copy.folders}</h2>
          <p className="folder-warning" id="folder-warning">
            <Icon name="alert" />
            {copy.folderWarning}
          </p>
          <ul className="entry-list">{folders.map(row)}</ul>
        </section>
      )}
    </>
  );
}
