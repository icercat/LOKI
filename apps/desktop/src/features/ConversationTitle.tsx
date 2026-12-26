import { titleWords } from "../lib/files";
import type { Conversation } from "../protocol/Conversation";
import { isRemarkThread } from "../state/remarks";
import { Icon } from "../ui/Icon";

export function ConversationTitle({ item }: { item?: Conversation }) {
  return (
    <>
      {item && isRemarkThread(item.id) && (
        <span className="conversation-eye" role="img" aria-label="看螢幕" title="看螢幕">
          <Icon name="eye" size={15} />
        </span>
      )}
      {titleWords(item?.title ?? "") || "新對話"}
    </>
  );
}
