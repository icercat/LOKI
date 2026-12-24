import type { HandedOver } from "../lib/files";
import { Icon } from "./Icon";

/** The files that came with a message. */
export function FileChips({ files }: { files: readonly HandedOver[] }) {
  if (files.length === 0) return null;
  return (
    <ul className="chips" aria-label="附上的檔案">
      {files.map(({ path, name }) => (
        <li key={path} className="chip" title={name}>
          <Icon name="file" size={16} />
          <span className="chip-name">{name}</span>
        </li>
      ))}
    </ul>
  );
}
