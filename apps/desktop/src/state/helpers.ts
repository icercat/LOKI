import { create } from "zustand";
import {
  applyHearing,
  applyVoice,
  type HelperJob,
  type HelperView,
  helperInstall,
  helperPause,
  helperRemove,
  helperStatus,
  type Session,
} from "../lib/platform";
import { isFinished } from "./reduce";
import { connect, notify, useLoki } from "./store";

const LOOK_EVERY_MS = 500;

/** What Loki can fetch for itself. Lives on while the settings are closed. */
export const useHelpers = create<Partial<Record<HelperJob, HelperView>>>(() => ({}));

const NAMES: Record<HelperJob, string> = { voice: "朗讀", hearing: "聽寫" };
const APPLY: Record<HelperJob, () => Promise<Session>> = {
  voice: () => applyVoice({ kind: "built_in", base_url: "" }),
  hearing: () => applyHearing({ kind: "built_in", base_url: "" }),
};

const keep = (job: HelperJob, view: HelperView): HelperView => {
  useHelpers.setState({ [job]: view });
  return view;
};

export const lookAtHelper = async (job: HelperJob): Promise<HelperView> =>
  keep(job, await helperStatus(job));

/** Taking a new voice into use restarts the host, which would cut a reply off. */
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

const following = new Set<HelperJob>();

/** Watches a download to its end, then takes what came into use. */
async function follow(job: HelperJob): Promise<void> {
  if (following.has(job)) return;
  following.add(job);
  try {
    let view = await lookAtHelper(job);
    while (view.installing) {
      await new Promise((resolve) => setTimeout(resolve, LOOK_EVERY_MS));
      view = await lookAtHelper(job);
    }
    if (!view.installed) return;
    await quiet();
    connect(await APPLY[job]());
    notify(`${NAMES[job]}已裝好`);
  } catch (error) {
    notify(`${NAMES[job]}沒有裝好：${String(error)}`);
  } finally {
    following.delete(job);
  }
}

export async function installHelper(job: HelperJob): Promise<void> {
  keep(job, await helperInstall(job));
  void follow(job);
}

export async function pauseHelper(job: HelperJob): Promise<void> {
  keep(job, await helperPause(job));
}

export async function removeHelper(job: HelperJob): Promise<void> {
  try {
    connect(await helperRemove(job));
  } finally {
    await lookAtHelper(job);
  }
}
