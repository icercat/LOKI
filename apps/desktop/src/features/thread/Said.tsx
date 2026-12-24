import { splitFiles } from "../../lib/files";
import { FileChips } from "../../ui/FileChips";

/** What the user wrote, with the files that came along. */
export function Said({ text }: { text: string }) {
  const { words, files } = splitFiles(text);
  return (
    <div className="said">
      <span className="visually-hidden">你：</span>
      {words && <p>{words}</p>}
      <FileChips files={files} />
    </div>
  );
}
