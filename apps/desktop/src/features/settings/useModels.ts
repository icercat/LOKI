import { create } from "zustand";
import { useHostForms, useRemoteForms } from "./HostForms";
import { useEffect, useMemo, useRef, useState } from "react";
import type { Dialect, Capabilities, ModelProbe } from "../../lib/platform";

export const OLLAMA_URL = "http://127.0.0.1:11434/v1";
const LOOKUP_DELAY_MS = 500;

export type Lookup = { state: "idle" | "looking" | "failed" } | {
  state: "found";
  models: string[];
  info?: Capabilities;
  measured?: Map<string, ModelProbe>;
  probe?: (name: string, embedding: boolean) => Promise<void>;
  scope?: string;
  pending?: boolean;
};

// Only share results for the same host, service and model revision during this app session.
const useMeasurements = create(() => ({ results: new Map<string, ModelProbe>() }));
let draftId = 0;

export const tags: Record<string, string> = {
  frames: "連拍",
  completion: "對話", vision: "看圖", video: "影片", tools: "工具", thinking: "思考",
  embedding: "向量", speech: "朗讀", audio: "音訊", transcription: "聽寫",
};

export function modelLabel(lookup: Lookup, name: string) {
  const info = lookup.state === "found" ? lookup.info?.[name] : undefined;
  const test = lookup.state === "found" ? lookup.measured?.get(name) : undefined;
  const labels: string[] = [];
  const describe = (caps: string[]) => caps.map((c) => tags[c] ?? c).join(" · ");
  if (test) {
    labels.push(test.verified.length ? "實測 " + describe(test.verified) : "本次未通過");
    const missing = Object.keys(test.issues);
    if (missing.length && test.verified.length) labels.push("未確認 " + describe(missing));
  }
  const reported = info?.capabilities?.filter((c) => !test?.verified.includes(c) && !(test && c in test.issues));
  if (reported?.length) labels.push("宣告 " + describe(reported));
  if (info?.error) labels.push("讀取失敗 HTTP " + info.error);
  if (info?.vram) labels.push("已載入 " + (info.vram / 2 ** 30).toFixed(1) + " GiB");
  if (info?.loaded_context) labels.push(`上下文 ${info.loaded_context.toLocaleString("zh-TW")}`);
  return name + "　" + (labels.join("｜") || "未實測");
}

export function maySee(lookup: Lookup, name: string) {
  if (lookup.state === "found" && lookup.measured?.get(name)?.verified.includes("vision")) return true;
  const capabilities = lookup.state === "found" ? lookup.info?.[name]?.capabilities : null;
  return !capabilities?.length || capabilities.includes("vision");
}


/** Asks a service for its models; only the latest question's answer counts.
 *  Another number of `tries` asks again. */
export function useModels(
  baseUrl: string | null,
  apiKey: string | null,
  tries = 0,
  dialect: Dialect = "openai_compatible",
): Lookup {
  const forms = useHostForms();
  const remote = useRemoteForms();
  const { listModels } = forms;
  const probeModel = "probeModel" in forms ? forms.probeModel : undefined;
  const results = useMeasurements((s) => s.results);
  // Never put a typed key or a URL containing credentials into the cache.
  const draft = useMemo(() => apiKey || /[?#@]/.test(baseUrl ?? "") ? ++draftId : 0, [apiKey, baseUrl]);
  const scope = JSON.stringify([remote?.endpoint ?? "embedded", remote?.deviceId, dialect, draft || baseUrl]);
  const modelCapabilities = "modelCapabilities" in forms ? forms.modelCapabilities : undefined;
  const [lookup, setLookup] = useState<Lookup>({ state: "idle" });
  const latest = useRef(0);
  useEffect(() => {
    latest.current += 1;
    const mine = latest.current;
    if (!baseUrl || !/^https?:\/\/.+/.test(baseUrl)) {
      setLookup({ state: "idle" });
      return;
    }
    setLookup({ state: "looking" });
    const finish = (next: Lookup) => {
      if (latest.current === mine) setLookup(next);
    };
    const timer = setTimeout(() => {
      listModels(dialect, baseUrl, apiKey).then(
        (models) => {
          finish({ state: "found", models });
          if (dialect !== "openai_compatible" || !models.length || !modelCapabilities) return;
          let url: URL;
          try { url = new URL(baseUrl); } catch { return; }
          if (url.port !== "11434" && url.hostname !== "ollama") return;
          const pending = modelCapabilities(baseUrl, apiKey, models);
          if (!pending) return;
          finish({ state: "found", models, pending: true });
          void pending.then(
            (info) => finish({ state: "found", models, info }),
            () => finish({ state: "found", models }),
          );
        },
        () => finish({ state: "failed" }),
      );
    }, LOOKUP_DELAY_MS);
    return () => clearTimeout(timer);
  }, [baseUrl, apiKey, tries, dialect, listModels, modelCapabilities]);
  if (!baseUrl || lookup.state !== "found") return lookup;
  const id = (name: string) => JSON.stringify([scope, name, lookup.info?.[name]?.digest]);
  const measured = new Map<string, ModelProbe>();
  for (const name of lookup.models) {
    const result = results.get(id(name));
    if (result) measured.set(name, result);
  }
  const probe = async (name: string, embedding: boolean) => {
    if (!probeModel) throw new Error("目前的主機無法執行實測");
    const result = await probeModel(dialect, baseUrl, apiKey, name, embedding);
    if (!Array.isArray(result?.verified) || !result.issues) throw new Error("請先更新伺服器，再重新實測");
    useMeasurements.setState(({ results }) => {
      const next = new Map(results);
      if (next.size >= 256) next.delete(next.keys().next().value!);
      next.set(id(name), result);
      return { results: next };
    });
  };
  return { ...lookup, scope, measured, probe: probeModel ? probe : undefined };
}
