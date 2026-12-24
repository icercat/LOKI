import { useMemo, useState } from "react";
import { IS_MAC } from "../../lib/accelerator";
import type { Conversation } from "../../protocol/Conversation";
import { titleWords } from "../../lib/files";
import { type DayGroup, dayGroup } from "../../lib/format";
import { MODEL_STATES } from "../../lib/explain";
import {
  deleteConversation,
  newConversation,
  openConversation,
  openSettings,
  useLoki,
} from "../../state/store";
import { useTheme } from "../../lib/theme";
import { Dialog } from "../../ui/Dialog";
import { Icon } from "../../ui/Icon";
import { Sprite } from "../../ui/Sprite";
import { VramMeter } from "./VramMeter";

export function Sidebar() {
  const conversations = useLoki((state) => state.conversations);
  const openId = useLoki((state) => state.openId);
  const name = useTheme((state) => state.theme.name);
  const [deleting, setDeleting] = useState<Conversation | null>(null);

  const groups = useMemo(() => {
    const now = Date.now();
    const byDay = new Map<DayGroup, Conversation[]>();
    for (const item of conversations) {
      const group = dayGroup(item.updated_at, now);
      byDay.set(group, [...(byDay.get(group) ?? []), item]);
    }
    return byDay;
  }, [conversations]);

  return (
    <nav className="sidebar" aria-label="對話">
      <div className={IS_MAC ? "sidebar-bar is-mac" : "sidebar-bar"} data-tauri-drag-region />
      <p className="sidebar-name">{name}</p>
      <button type="button" className="button compose" onClick={newConversation}>
        <Icon name="compose" size={16} />
        新對話
        <kbd>{IS_MAC ? "⌘N" : "Ctrl N"}</kbd>
      </button>

      <div className="sidebar-list">
        {[...groups].map(([group, items]) => (
          <section key={group} aria-label={group}>
            <h2 className="sidebar-group">{group}</h2>
            <ul>
              {items.map((item) => (
                <li key={item.id} className="conversation">
                  <button
                    type="button"
                    className="conversation-open"
                    aria-current={item.id === openId}
                    onClick={() => openConversation(item.id)}
                  >
                    {titleWords(item.title) || "新對話"}
                  </button>
                  {item.title && (
                    <button
                      type="button"
                      className="icon-button"
                      aria-label={`刪除「${titleWords(item.title)}」`}
                      onClick={() => setDeleting(item)}
                    >
                      <Icon name="delete" size={16} />
                    </button>
                  )}
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>

      <VramMeter />
      <HostButton />

      {deleting && (
        <Dialog className="confirm" label="刪除對話" onClose={() => setDeleting(null)}>
          <h2 className="dialog-title">刪除這個對話？</h2>
          <p>「{titleWords(deleting.title)}」的訊息與過程會一併刪除，無法復原</p>
          <div className="confirm-actions">
            <button type="button" className="button" autoFocus onClick={() => setDeleting(null)}>
              保留
            </button>
            <button
              type="button"
              className="button button-danger"
              onClick={() => {
                void deleteConversation(deleting.id);
                setDeleting(null);
              }}
            >
              刪除
            </button>
          </div>
        </Dialog>
      )}
    </nav>
  );
}

function HostButton() {
  const { theme, character } = useTheme();
  const status = useLoki((state) => state.status);
  const link = useLoki((state) => state.link);
  const isRemote = useLoki((state) => state.session?.mode === "remote");

  const model = status?.model_slot === "scripted" ? "模擬模型" : (status?.model ?? theme.name);
  const isBad = link !== "online" || (status !== null && status.model_state !== "ready");
  const state =
    link === "connecting"
      ? "連線中"
      : link !== "online"
        ? "未連線"
        : status
          ? MODEL_STATES[status.model_state]
          : "檢查中";

  return (
    <button type="button" className="host" onClick={() => openSettings(true)} aria-label="設定">
      <span className="host-face">
        <Sprite character={character} action="idle" height={34} />
      </span>
      <span className="host-text">
        <span className="host-model">{model}</span>
        <span className={`host-state ${isBad && link !== "connecting" ? "is-bad" : ""}`}>
          {state}
          {isRemote && status ? ` · ${status.host_name}` : ""}
        </span>
      </span>
      <Icon name="settings" />
    </button>
  );
}
