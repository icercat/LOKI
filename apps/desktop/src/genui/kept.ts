import { useCallback, useState } from "react";
import { createStore, useStore, type StoreApi } from "zustand";
import { useLoki } from "../state/store";

/** Outlives the component: what was turned to stays while another conversation
    is open. */
const kept = new Map<string, unknown>();

/** Like `useState`, for one part of one reply. */
export function useKept<T>(id: string, initial: T): [T, (next: T) => void] {
  const [value, setValue] = useState<T>(() => (kept.has(id) ? (kept.get(id) as T) : initial));
  const keep = useCallback(
    (next: T) => {
      kept.set(id, next);
      setValue(next);
    },
    [id],
  );
  return [value, keep];
}

interface Editor<T> {
  value: T;
  saved: T;
  sending: boolean;
  sent: string | null;
}

// An editor in another conversation has no mounted form for the updater to see.
// Only a boolean goes into the document, never an id or any of the edited text.
function remember<T>(id: string, editor: StoreApi<Editor<T>>) {
  const { openId } = useLoki.getState();
  let marker: HTMLSpanElement | undefined;
  const refresh = () => {
    const { value, saved, sending, sent } = editor.getState();
    if (!sending && value === saved && sent === null) {
      forget();
      return;
    }
    if (openId && useLoki.getState().openId !== openId && (sending || value !== saved)) {
      if (marker) return;
      marker = document.createElement("span");
      marker.hidden = true;
      marker.dataset.updateDirty = "true";
      document.body.append(marker);
    } else {
      marker?.remove();
      marker = undefined;
    }
  };
  const stopEditing = editor.subscribe(refresh);
  const stopWatching = useLoki.subscribe((next, before) => {
    // Quick explicitly resets its previous conversation when it starts over.
    const reset = before.openId === openId && next.openId === null && openId !== null;
    const removed = openId && next.conversations !== before.conversations &&
      !next.conversations.some(item => item.id === openId);
    if (next.session !== before.session || reset || removed) {
      forget();
    } else if (next.openId !== before.openId) refresh();
  });
  function forget() {
    marker?.remove();
    kept.delete(id);
    stopEditing();
    stopWatching();
  }
  kept.set(id, editor);
}

/** A reply can unmount and reopen while the host is still accepting an edit. */
export function useEditor<T>(id: string, initial: T) {
  const [store] = useState(() => {
    const existing = kept.get(id) as StoreApi<Editor<T>> | undefined;
    if (existing) return existing;
    return createStore<Editor<T>>(() => ({
      value: initial, saved: initial, sending: false, sent: null,
    }));
  });
  const { value, saved, sending, sent } = useStore(store);
  const change = (patch: Partial<Editor<T>>) => {
    if (!kept.has(id)) remember(id, store);
    store.setState(patch);
  };
  const edit = (next: T) => change({ value: next });
  const discard = () => edit(saved);
  const send = async (label: string, submit: () => Promise<boolean>) => {
    if (store.getState().sending || store.getState().sent !== null) return;
    change({ sending: true });
    try {
      // The draft may have changed again before the reply arrived.
      if (await submit()) store.setState({ saved: value, sent: label });
    } catch {
      // A failed request leaves the last accepted version unchanged for retry.
    } finally {
      store.setState({ sending: false });
    }
  };
  return { value, edit, discard, send, sending, sent, dirty: value !== saved };
}
