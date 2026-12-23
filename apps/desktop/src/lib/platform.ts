import { invoke, isTauri } from "@tauri-apps/api/core";

/** Where the app gets its host from. `error` is set when it could not start. */
export interface Session {
  mode: "embedded" | "remote";
  url: string;
  token: string;
  device_name: string;
  error: string | null;
}

export interface Settings {
  mode: "embedded" | "remote";
  remote_url: string;
  model: ModelSettings;
  sharing: boolean;
  /** Addresses other devices can use, when sharing. */
  addresses: string[];
  data_dir: string;
}

export interface ModelSettings {
  kind: "scripted" | "openai_compatible";
  base_url: string;
  model: string;
  /** The only address the stored key is for. */
  key_url: string | null;
}

export interface ModelChange {
  kind: ModelSettings["kind"];
  base_url: string;
  model: string;
  /** `null` uses the stored key, if it was entered for this address. */
  api_key: string | null;
}

const WEB_KEY = "loki.web-endpoint";

/** The desktop shell. In a plain browser only a remote host is possible. */
export const isDesktop = isTauri();

export async function loadSession(): Promise<Session> {
  if (isDesktop) return invoke<Session>("session");
  const saved = localStorage.getItem(WEB_KEY);
  const endpoint = saved ? (JSON.parse(saved) as { url: string; token: string }) : null;
  return {
    mode: "remote",
    url: endpoint?.url ?? "",
    token: endpoint?.token ?? "",
    device_name: "browser",
    error: endpoint ? null : "not_configured",
  };
}

export async function useRemoteHost(url: string, token: string): Promise<Session> {
  if (isDesktop) return invoke<Session>("use_remote_host", { url, token });
  localStorage.setItem(WEB_KEY, JSON.stringify({ url, token }));
  return loadSession();
}

export const useEmbeddedHost = () => invoke<Session>("use_embedded_host");
export const loadSettings = () => invoke<Settings>("settings");
export const applyModel = (change: ModelChange) => invoke<Session>("apply_model", { change });
export const setSharing = (sharing: boolean) => invoke<Session>("set_sharing", { sharing });
export const listModels = (baseUrl: string, apiKey: string | null) =>
  invoke<string[]>("list_models", { baseUrl, apiKey });
export const openDataFolder = () => invoke<void>("open_data_folder");

/** Accepts `192.168.1.5`, `host:8765`, `http://…` or a full ws address. */
export function hostUrl(input: string): string | null {
  const text = input.trim();
  if (!text) return null;
  const schemed = /^[a-z]+:\/\//i.test(text) ? text : `ws://${text}`;
  try {
    const url = new URL(schemed.replace(/^http/i, "ws"));
    if (!/^wss?:$/.test(url.protocol) || !url.hostname) return null;
    if (!url.port && url.protocol === "ws:") url.port = "8765";
    return `${url.protocol}//${url.host}/v1/ws`;
  } catch {
    return null;
  }
}
