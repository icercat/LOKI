import { createContext, useContext } from "react";
import * as local from "../../lib/platform";
import { request } from "../../state/store";

type Section = "model" | "memory" | "hearing" | "search" | "dream" | "commands" | "files";
export type ServerValues = Pick<local.Settings, Section | "exam"> & {
  helpers: Record<Exclude<local.HelperJob, "voice" | "vision">, boolean>;
};

export async function serverCall<T>(action: string, value: unknown = null): Promise<T> {
  const answer = await request({ type: "settings.form", data: { action, value } }, 90_000);
  if (answer.type !== "settings.form") throw new Error("請先更新伺服器，再重新連線");
  return answer.data.value as T;
}

type Forms = Pick<typeof local, "applyModel" | "applyMemory" | "applyHearing" |
  "applyFiles" | "applyCommands" | "applySearch" | "setDreaming" | "listModels" | "modelCapabilities" | "probeModel" |
  "codexStatus" | "codexSignIn" | "examineReviewer">;

export function serverForms(
  session: local.Session,
  saved: ServerValues,
  update: (values: ServerValues, needsRestart: boolean) => void,
): Forms {
  const save = async (section: Section, change: unknown) => {
    const values = await serverCall<ServerValues>("save", { section, previous: saved[section], change });
    update(values, true);
    return session;
  };
  return {
    applyModel: (change) => save("model", change),
    applyMemory: (change) => save("memory", change),
    applyHearing: (change) => save("hearing", change),
    applySearch: (change) => save("search", change),
    applyFiles: (change) => save("files", change),
    applyCommands: (change) => save("commands", change),
    setDreaming: (enabled) => save("dream", enabled),
    probeModel: (kind, baseUrl, apiKey, model, embedding) =>
      serverCall<local.ModelProbe>("probe_model", { kind, base_url: baseUrl, api_key: apiKey, model, embedding }),
    modelCapabilities: (baseUrl, apiKey, names) =>
      serverCall<local.Capabilities>("capabilities", { kind: "openai_compatible", base_url: baseUrl, api_key: apiKey, names }),
    listModels: (kind, baseUrl, apiKey) =>
      serverCall<string[]>("models", { kind, base_url: baseUrl, api_key: apiKey }),
    codexStatus: () => serverCall<local.CodexState>("codex"),
    codexSignIn: () => Promise.reject("請先在伺服器上執行 codex login，再重新檢查"),
    examineReviewer: async () => {
      const values = await serverCall<ServerValues>("exam");
      if (!values.exam) throw new Error("伺服器尚未設定審查模型");
      update(values, true);
      return { session, exam: values.exam };
    },
  };
}

export const HostForms = createContext<{ actions: Forms; saved: ServerValues; deviceId?: string; endpoint?: string; installed(job: Exclude<local.HelperJob, "voice" | "vision">, ready: boolean): void } | null>(null);
export const useRemoteForms = () => useContext(HostForms);
export const useHostForms = () => useRemoteForms()?.actions ?? local;
