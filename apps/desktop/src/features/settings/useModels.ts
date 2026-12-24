import { useHostForms } from "./HostForms";
import { useEffect, useRef, useState } from "react";
import { type Dialect, } from "../../lib/platform";

export const OLLAMA_URL = "http://127.0.0.1:11434/v1";
const LOOKUP_DELAY_MS = 500;

export type Lookup = { state: "idle" | "looking" | "failed" } | { state: "found"; models: string[] };

/** Asks a service for its models; only the latest question's answer counts.
 *  Another number of `tries` asks again. */
export function useModels(
  baseUrl: string | null,
  apiKey: string | null,
  tries = 0,
  dialect: Dialect = "openai_compatible",
): Lookup {
  const { listModels } = useHostForms();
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
        (models) => finish({ state: "found", models }),
        () => finish({ state: "failed" }),
      );
    }, LOOKUP_DELAY_MS);
    return () => clearTimeout(timer);
  }, [baseUrl, apiKey, tries, dialect, listModels]);
  return lookup;
}
