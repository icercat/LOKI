import { folderOf, nameOf } from "../../lib/files";
import { useTheme } from "../../lib/theme";
import type { FileChange } from "../../protocol/FileChange";
import type { TurnView } from "../../protocol/TurnView";
import { Diff, Extent } from "../../ui/Diff";
import { Icon } from "../../ui/Icon";
import { AskActions } from "./AskActions";
import { useAnswer } from "./useAnswer";

/** A change to a file that waits for a yes: which file, then every line. */
export function ChangeCard({ turn, change }: { turn: TurnView; change: FileChange }) {
  const loki = useTheme((state) => state.theme.name);
  const asked = useAnswer(turn);
  const { path, is_new: isNew, diff, added, removed } = change;
  const verb = isNew ? "新增" : "修改";
  const name = nameOf(path);
  const folder = folderOf(path);
  return (
    <div className="ask is-wide" role="group" aria-label={`${verb}檔案：${name}`}>
      <div className="ask-main">
        <span className="ask-mark">
          <Icon name={isNew ? "fileAdd" : "fileEdit"} />
        </span>
        <div>
          <p className="ask-title">
            {name}
            <Extent added={added} removed={removed} />
          </p>
          <p className="ask-who">
            {loki} 想{verb}這個檔案
          </p>
        </div>
        {folder && (
          <p className="ask-note">
            <Icon name="folder" size={14} />
            <span className="data">{folder}</span>
          </p>
        )}
        <Diff text={diff} />
      </div>
      <AskActions {...asked} no="不要" once="允許一次" lasting="這段對話 15 分鐘內都可以修改檔案" />
    </div>
  );
}
