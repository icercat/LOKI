import { answerLook, isDesktop, type LookErrand, type ScreenReport, onLookErrand } from "../lib/platform";
import { RequestError } from "../lib/socket";
import { canUseCapture } from "./privacy";
import { request, useLoki } from "./store";

/** Longer than a host waits for its model. */
const LOOK_TIMEOUT_MS = 130_000;

const explain = (error: unknown): string => {
  const code = error instanceof RequestError ? error.code : "";
  if (code === "offline") return "目前沒有連上伺服器";
  if (code === "timeout") return "伺服器太久沒有回應";
  if (code === "forbidden") return "這台裝置沒有伺服器的管理權限";
  return error instanceof Error ? error.message : String(error);
};

async function lookThrough({ url, picture, model, service, game, game_title, commentary, lively, threshold, epoch }: LookErrand): Promise<ScreenReport> {
  // The picture is for the host that the user named, and for no other one.
  if (!canUseCapture(epoch)) throw new Error("隱私狀態已變更，截圖未傳送");
  if (useLoki.getState().session?.url !== url) throw new Error("已改為連接其他主機");
  // Pre-0.3.12 servers require this field. Keep prior remarks on the Client.
  const value = { picture, said: [], model, service, game, game_title, commentary, lively, threshold };
  const answer = await request({ type: "settings.form", data: { action: "look", value } }, LOOK_TIMEOUT_MS);
  if (answer.type !== "settings.form") throw new Error("請先更新伺服器，再重新連線");
  return answer.data.value as ScreenReport;
}

/** Hands pictures of the screen to the model of a remote host. */
export async function followErrands(): Promise<void> {
  if (!isDesktop) return;
  await onLookErrand((errand) => {
    void lookThrough(errand)
      .then(
        (report) => answerLook(errand.id, report, null),
        (error) => error instanceof RequestError && error.code === "busy" && errand.service !== null
          ? answerLook(errand.id, null, explain(error), true)
          : answerLook(errand.id, null, explain(error)),
      )
      .catch(console.error);
  });
}
