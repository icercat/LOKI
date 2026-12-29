import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { create } from "zustand";

interface Status {
  epoch: number;
  paused: boolean;
  shortcut: boolean;
  saved: boolean;
}

const native = "__TAURI_INTERNALS__" in window && window.top === window;
export const usePrivacy = create<Status>(() => ({
  epoch: -1, paused: native, shortcut: false, saved: true,
}));

export function canUseCapture(epoch?: number): boolean {
  const state = usePrivacy.getState();
  return !state.paused && (epoch === undefined ? !native : state.epoch === epoch);
}

// A slower initial IPC response must never undo a newer keyboard event.
function accept(status: Status) {
  if (Number.isSafeInteger(status?.epoch) && status.epoch >= usePrivacy.getState().epoch) {
    usePrivacy.setState(status);
  }
}

export async function followPrivacy(): Promise<void> {
  if (!native) return;
  let listening = false;
  const sync = async () => {
    try {
      if (!listening) {
        await listen<Status>("privacy-changed", event => accept(event.payload));
        listening = true;
      }
      accept(await invoke<Status>("privacy_status"));
    } catch {
      // Stay paused while the application can't confirm its native state.
      usePrivacy.setState({ paused: true, shortcut: false });
      window.setTimeout(() => void sync(), 2000);
    }
  };
  await sync();
}

export async function setPrivacy(paused: boolean): Promise<void> {
  accept(await invoke<Status>("set_privacy", { paused }));
}
