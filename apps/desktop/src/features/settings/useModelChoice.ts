import { useHostForms } from "./HostForms";
import { useState } from "react";
import { type Dialect, type ModelSettings, type Session, type TokenLimits } from "../../lib/platform";
import { useApply } from "./useApply";
import { type CodexLink, useCodex } from "./useCodex";
import { type Lookup, OLLAMA_URL, useModels } from "./useModels";

export type Source = "scripted" | "codex" | "ollama" | "other";

export const sourceOf = ({ kind, base_url }: ModelSettings): Source => {
  if (kind === "scripted" || kind === "codex") return kind;
  return kind === "openai_compatible" && base_url === OLLAMA_URL ? "ollama" : "other";
};

export interface ModelChoice {
  kind: ModelSettings["kind"];
  baseUrl: string;
  source: Source;
  choose(next: Source): void;
  /** What the other service speaks. */
  dialect: Dialect;
  setDialect(dialect: Dialect): void;
  otherUrl: string;
  setOtherUrl(url: string): void;
  model: string;
  setModel(model: string): void;
  /** A key typed just now; `null` leaves the stored one in place. */
  apiKey: string | null;
  setApiKey(key: string | null): void;
  hasStoredKey: boolean;
  /** What the chosen service offers, empty until it is known. */
  models: readonly string[];
  lookup: Lookup;
  lookAgain(): void;
  codex: CodexLink;
  isReady: boolean;
  /** Nothing was changed from what is in use. */
  isSaved: boolean;
  isApplying: boolean;
  problem: string | null;
  apply(limits?: TokenLimits): Promise<boolean>;
}

export const offeredBy = (source: Source, codex: CodexLink, lookup: Lookup): readonly string[] => {
  if (source === "codex") return codex.status?.state === "ready" ? codex.status.models : [];
  return lookup.state === "found" ? lookup.models : [];
};

/** Which model is to be used, from the first look for services to taking it into use. */
export function useModelChoice(
  saved: ModelSettings,
  onApplied: (session: Session) => void,
  first: Source = sourceOf(saved),
): ModelChoice {
  const { applyModel } = useHostForms();
  const [source, setSource] = useState(first);
  const [otherUrl, setUrl] = useState(first === "other" ? saved.base_url : (saved.key_url ?? ""));
  const [dialect, setDialect] = useState<Dialect>(
    saved.kind === "anthropic_compatible" ? saved.kind : "openai_compatible",
  );
  const [model, setModel] = useState(first === sourceOf(saved) ? saved.model : "");
  const [apiKey, setApiKey] = useState<string | null>(null);
  const [tries, setTries] = useState(0);
  const { apply, isApplying, problem, forget } = useApply(onApplied);

  const baseUrl = source === "ollama" ? OLLAMA_URL : source === "other" ? otherUrl.trim() : "";
  const spoken = source === "other" ? dialect : "openai_compatible";
  const kind = source === "scripted" || source === "codex" ? source : spoken;
  const lookup = useModels(baseUrl || null, apiKey, tries, spoken);
  const codex = useCodex(source === "codex");
  const models = offeredBy(source, codex, lookup);
  const name = source === "scripted" ? "" : model.trim();

  return {
    kind,
    baseUrl,
    source,
    choose: (next) => {
      setSource(next);
      setApiKey(null);
      setModel(next === sourceOf(saved) ? saved.model : "");
      forget();
    },
    dialect,
    setDialect: (next) => {
      setDialect(next);
      setModel(source === sourceOf(saved) && next === saved.kind ? saved.model : "");
      forget();
    },
    otherUrl,
    setOtherUrl: (url) => {
      setUrl(url);
      // A key typed for one address is never offered to the next.
      setApiKey(null);
    },
    model,
    setModel,
    apiKey,
    setApiKey,
    hasStoredKey: saved.key_url !== null && baseUrl === saved.key_url,
    models,
    lookup,
    lookAgain: () => setTries((known) => known + 1),
    codex,
    isReady:
      source === "scripted" ||
      (source === "codex" ? models.includes(model) : baseUrl !== "" && name !== ""),
    isSaved:
      source === sourceOf(saved) &&
      kind === saved.kind &&
      apiKey === null &&
      (source === "scripted" || (name === saved.model && baseUrl === saved.base_url)),
    isApplying,
    problem,
    apply: async (limits) => {
      const change = { kind, base_url: baseUrl, model: name, api_key: apiKey, ...(limits && { limits }) };
      const isDone = await apply(() => applyModel(change));
      if (isDone) setApiKey(null);
      return isDone;
    },
  };
}
