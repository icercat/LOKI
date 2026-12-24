import { useHostForms, useRemoteForms } from "./HostForms";
import { useEffect, useState } from "react";
import { EMBEDDING, isEmbedding } from "../../lib/models";
import { type MemorySettings, type Session } from "../../lib/platform";
import { useHelpers } from "../../state/helpers";
import { useApply } from "./useApply";
import { type Lookup, OLLAMA_URL, useModels } from "./useModels";

export type Finder = "off" | "lexical" | "built_in" | "ollama" | "other";

export const finderOf = ({ kind, base_url }: MemorySettings): Finder =>
  kind !== "openai_compatible" ? kind : base_url === OLLAMA_URL ? "ollama" : "other";

export interface MemoryChoice {
  finder: Finder;
  choose(next: Finder): void;
  otherUrl: string;
  setOtherUrl(url: string): void;
  /** A key typed just now; `null` leaves the stored one in place. */
  apiKey: string | null;
  setApiKey(key: string | null): void;
  hasStoredKey: boolean;
  model: string;
  setModel(model: string): void;
  /** What the service offers for this, empty until it is known. */
  models: readonly string[];
  lookup: Lookup;
  lookAgain(): void;
  isReady: boolean;
  /** Nothing was changed from what is in use. */
  isSaved: boolean;
  isApplying: boolean;
  problem: string | null;
  apply(): Promise<boolean>;
}

/** How memories are to be found, from looking for a model to taking it into use. */
export function useMemoryChoice(
  saved: MemorySettings,
  onApplied: (session: Session) => void,
  first: Finder = finderOf(saved),
): MemoryChoice {
  const { applyMemory } = useHostForms();
  const used = finderOf(saved);
  const [finder, setFinder] = useState(first);
  const [otherUrl, setUrl] = useState(used === "other" ? saved.base_url : "");
  const [model, setModel] = useState(first === used ? saved.model : "");
  const [apiKey, setApiKey] = useState<string | null>(null);
  const [tries, setTries] = useState(0);
  const remote = useRemoteForms();
  const localInstalled = useHelpers(({ memory }) => memory?.installed === true);
  const isInstalled = remote?.saved.helpers.memory ?? localInstalled;
  const { apply, isApplying, problem, forget } = useApply(onApplied);

  const isService = finder === "ollama" || finder === "other";
  const baseUrl = finder === "ollama" ? OLLAMA_URL : finder === "other" ? otherUrl.trim() : "";
  const lookup = useModels(baseUrl || null, apiKey, tries);
  const models = lookup.state === "found" ? lookup.models.filter(isEmbedding) : [];
  const best = models.find((name) => name.startsWith(EMBEDDING)) ?? models[0];
  useEffect(() => {
    if (best && model === "") setModel(best);
  }, [best, model]);

  const name = isService ? model.trim() : "";
  const isAddress = /^https?:\/\/.+/.test(baseUrl);
  return {
    finder,
    choose: (next) => {
      setFinder(next);
      setApiKey(null);
      setModel(next === used ? saved.model : "");
      forget();
    },
    otherUrl,
    setOtherUrl: (url) => {
      setUrl(url);
      // A key typed for one address is never offered to the next.
      setApiKey(null);
    },
    apiKey,
    setApiKey,
    hasStoredKey: saved.has_key && baseUrl === saved.base_url,
    model,
    setModel,
    models,
    lookup,
    lookAgain: () => setTries((known) => known + 1),
    isReady: isService ? isAddress && name !== "" : finder !== "built_in" || isInstalled,
    isSaved:
      finder === used &&
      apiKey === null &&
      (!isService || (name === saved.model && baseUrl === saved.base_url)),
    isApplying,
    problem,
    apply: async () => {
      const kind = isService ? "openai_compatible" : finder;
      const change = { kind, base_url: baseUrl, model: name, api_key: apiKey } as const;
      const isDone = await apply(() => applyMemory(change));
      if (isDone) setApiKey(null);
      return isDone;
    },
  };
}
