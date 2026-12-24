import { useRef } from "react";
import { attach } from "../../state/attachments";
import { IconButton } from "../../ui/IconButton";

/** Opens the system's own window for choosing files. */
export function AttachButton({ conversationId }: { conversationId: string }) {
  const input = useRef<HTMLInputElement>(null);
  return (
    <>
      <input
        ref={input}
        type="file"
        multiple
        hidden
        aria-label="選擇檔案"
        onChange={({ currentTarget }) => {
          const files = [...(currentTarget.files ?? [])];
          // Or the same file could not be chosen again.
          currentTarget.value = "";
          if (files.length > 0) void attach(conversationId, files);
        }}
      />
      <IconButton
        icon="attach"
        label="加入檔案"
        className="icon-button attach"
        onClick={() => input.current?.click()}
      />
    </>
  );
}
