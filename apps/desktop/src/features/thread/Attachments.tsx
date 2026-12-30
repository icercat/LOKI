import { fileSize } from "../../lib/sizes";
import { type Attachment, attachmentsOf, removeAttachment, useAttachments } from "../../state/attachments";
import { Icon } from "../../ui/Icon";
import { Meter } from "../../ui/Meter";

/** What goes with the next message, and how far each file has come. */
export function Attachments({ conversationId }: { conversationId: string }) {
  const files = useAttachments(attachmentsOf(conversationId));
  if (files.length === 0) return null;
  return (
    <ul className="chips composer-files" aria-label="要附上的檔案">
      {files.map((file) => (
        <Chip key={file.id} file={file} onRemove={() => removeAttachment(conversationId, file.id)} />
      ))}
    </ul>
  );
}

function Chip({ file, onRemove }: { file: Attachment; onRemove(): void }) {
  const { name, size, sent, path, problem } = file;
  const isSending = !file.image && path === null && problem === null;
  return (
    <li className={problem ? "chip is-bad" : "chip"} title={name}>
      <Icon name={problem ? "alert" : "file"} size={16} />
      <span className="chip-name">{name}</span>
      {problem ? (
        <span className="chip-note" role="alert">
          {problem}
        </span>
      ) : (
        <span className="chip-note">{file.image && "Omni · 送出時附上 · "}{fileSize(size)}</span>
      )}
      <button
        type="button"
        className="chip-remove"
        aria-label={`移除檔案：${name}`}
        title="移除"
        onClick={onRemove}
      >
        <Icon name="close" size={14} />
      </button>
      {isSending && (
        <Meter
          label={`${name} 傳送中`}
          value={sent}
          max={size}
          text={`${Math.round((sent / Math.max(1, size)) * 100)}%`}
        />
      )}
    </li>
  );
}
