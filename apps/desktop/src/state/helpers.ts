import { localVoiceChanged } from "./speech";
import { create } from "zustand";
import {
  applyHearing,
  applyMemory,
  applyVoice,
  type HelperJob,
  type HelperView,
  helperInstall,
  helperPause,
  helperRemove,
  helperStatus,
  loadSettings,
  type Session,
} from "../lib/platform";
import { isFinished } from "./reduce";
import { connect, notify, useLoki } from "./store";

const LOOK_EVERY_MS = 500;

/** What Loki can fetch for itself. Lives on while the settings are closed. */
export const useHelpers = create<Partial<Record<HelperJob, HelperView>>>(() => ({}));

const NAMES: Record<HelperJob, string> = { voice: "朗讀", hearing: "聽寫", memory: "記憶模型", vision: "本機看圖" };
const APPLY: Record<Exclude<HelperJob, "voice" | "vision">, () => Promise<Session>> = {
  hearing: () => applyHearing({ kind: "built_in", base_url: "" }),
  memory: () => applyMemory({ kind: "built_in", base_url: "", model: "", api_key: null }),
};

const keep = (job: HelperJob, view: HelperView): HelperView => {
  useHelpers.setState({ [job]: view });
  return view;
};

export const lookAtHelper = async (job: HelperJob): Promise<HelperView> =>
  keep(job, await helperStatus(job));

/** Changing hearing or memory restarts the host, which would cut a reply off. */
function quiet(): Promise<void> {
  const isQuiet = () => useLoki.getState().turns.every(({ status }) => isFinished(status));
  if (isQuiet()) return Promise.resolve();
  return new Promise((resolve) => {
    const stop = useLoki.subscribe(() => {
      if (!isQuiet()) return;
      stop();
      resolve();
    });
  });
}

const kindOf = async (job: HelperJob): Promise<string> => job === "vision" ? "local" : (await loadSettings())[job].kind;

const following = new Map<HelperJob, symbol>();

/** Watches a download to its end, then takes what came into use. */
async function follow(job: HelperJob, activate = true): Promise<void> {
  const ticket = Symbol();
  following.set(job, ticket);
  const current = () => following.get(job) === ticket;
  try {
    const [before, first] = await Promise.all([activate ? kindOf(job) : null, lookAtHelper(job)]);
    let view = first;
    while (view.installing) {
      await new Promise((resolve) => setTimeout(resolve, LOOK_EVERY_MS));
      if (!current()) return;
      view = await lookAtHelper(job);
    }
    if (!current() || !view.installed) return;
    if (!activate) {
      notify("本機語音辨識已就緒，可開啟「喂 Loki」。聽寫設定保持不變。");
      return;
    }
    if (job === "vision") { notify("本機看圖已裝好"); return; }
    await quiet();
    if (!current()) return;
    // Something else was chosen in the meantime, and that choice stands.
    if ((await kindOf(job)) !== before) {
      notify(`${NAMES[job]}已下載，可以在設定裡改用`);
      return;
    }
    if (job === "voice") {
      const voice = { kind: "built_in", base_url: "" } as const;
      await applyVoice(voice);
      localVoiceChanged(voice);
    } else {
      connect(await APPLY[job]());
    }
    notify(`${NAMES[job]}已裝好`);
  } catch (error) {
    notify(`${NAMES[job]}沒有裝好：${String(error)}`);
  } finally {
    if (current()) following.delete(job);
  }
}

export async function installHelper(job: HelperJob): Promise<void> {
  keep(job, await helperInstall(job));
  void follow(job);
}

/** Install the local recognizer without adopting it as the dictation provider. */
export async function installLocalEar(): Promise<void> {
  keep("hearing", await helperInstall("hearing"));
  void follow("hearing", false);
}

export async function pauseHelper(job: HelperJob): Promise<void> {
  following.delete(job);
  keep(job, await helperPause(job));
}

export async function removeHelper(job: HelperJob): Promise<void> {
  following.delete(job);
  try {
    const session = await helperRemove(job);
    if (job === "voice") localVoiceChanged((await loadSettings()).voice);
    else if (job !== "vision") connect(session);
  } finally {
    await lookAtHelper(job);
  }
}
