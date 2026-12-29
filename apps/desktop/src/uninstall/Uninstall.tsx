import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { Icon } from "../ui/Icon";
import { chinese, english } from "./copy";
import { Entries, type Entry, isLokiData } from "./Entries";

interface Manifest {
  zh: boolean;
  entries: Entry[];
  warnings: string[];
}

type Page =
  | { step: "loading" }
  | { step: "unavailable"; error: string }
  | { step: "choose"; validation?: string }
  | { step: "review"; text: string; cancelled?: boolean }
  | { step: "result"; errors: string[]; finishError?: string };

const confirmation = "DELETE";

function Messages({ messages }: { messages: string[] }) {
  return (
    <ul className="uninstall-messages">
      {messages.map((message, index) => (
        <li key={index}><Icon name="alert" /><span>{message}</span></li>
      ))}
    </ul>
  );
}

export function Uninstall() {
  const [manifest, setManifest] = useState<Manifest>();
  const [page, setPage] = useState<Page>({ step: "loading" });
  const [selected, setSelected] = useState(new Set<number>());
  const [pending, setPending] = useState<"apply" | "finish" | null>(null);
  const started = useRef(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const zh = manifest?.zh ?? navigator.language.startsWith("zh");
  const copy = zh ? chinese : english;
  const busy = pending !== null || page.step === "loading";
  const chosen = manifest?.entries.filter((e) => e.blocked === null && selected.has(e.id)) ?? [];
  const hasFolders = chosen.some((entry) => !isLokiData(entry));
  const confirmed =
    page.step === "review" && chosen.length > 0 && (!hasFolders || page.text === confirmation);
  const cancelled = page.step === "review" && page.cancelled;

  async function load() {
    setPage({ step: "loading" });
    try {
      const data = await invoke<Manifest>("uninstall_manifest");
      setManifest(data);
      // A shared ID would let the bulk action select an external folder.
      if (new Set(data.entries.map((entry) => entry.id)).size !== data.entries.length) {
        setPage({ step: "unavailable", error: (data.zh ? chinese : english).duplicate });
        return;
      }
      setPage({ step: "choose" });
    } catch (error) {
      setPage({ step: "unavailable", error: String(error) });
    }
  }

  useEffect(() => {
    if (started.current) return;
    started.current = true;
    void load();
  }, []);

  useEffect(() => {
    document.documentElement.lang = zh ? "zh-TW" : "en";
    document.title = copy.title;
    heading.current?.focus();
  }, [zh, copy, page.step, cancelled]);

  function choose(entries: Entry[], checked: boolean) {
    if (page.step === "choose" && page.validation) setPage({ step: "choose" });
    const next = new Set(selected);
    for (const entry of entries) {
      if (entry.blocked !== null) continue;
      if (checked) next.add(entry.id);
      else next.delete(entry.id);
    }
    setSelected(next);
  }

  async function finish(proceed: boolean) {
    setPending("finish");
    try {
      await invoke("uninstall_finish", { proceed });
    } catch (error) {
      // Retrying the handoff must never run deletion a second time.
      const errors = page.step === "result" ? page.errors : [];
      setPage({ step: "result", errors, finishError: String(error) });
      setPending(null);
    }
  }

  async function apply() {
    if (busy || page.step !== "review" || !confirmed) return;
    setPending("apply");
    try {
      const ids = chosen.map((entry) => entry.id);
      const result = await invoke<{ cancelled: boolean; errors: string[]; validation: string | null }>(
        "uninstall_apply", { ids, confirmation: page.text },
      );
      if (result.validation) {
        setPage({ step: "choose", validation: result.validation });
      } else if (result.errors.length) {
        setPage({ step: "result", errors: result.errors });
      } else if (result.cancelled) {
        setPage({ step: "review", text: "", cancelled: true });
      } else {
        await finish(true);
        return;
      }
    } catch (error) {
      setPage({ step: "result", errors: [String(error)] });
    }
    setPending(null);
  }

  let title = copy.title;
  let note = copy.choose;
  if (page.step === "loading") note = copy.loading;
  if (page.step === "unavailable") note = copy.loadFailed;
  if (page.step === "review") {
    title = copy.confirm;
    note = copy.irreversible;
  }
  if (page.step === "result") {
    title = page.errors.length ? copy.partial : copy.finishFailed;
    note = page.errors.length ? copy.partialNote : "";
  }
  if (pending === "apply") note = copy.applying;
  if (pending === "finish") note = copy.finishing;

  return (
    <main className="uninstall" aria-labelledby="title">
      <header>
        <img src="/icon.png" alt="" width="40" height="40" />
        <div>
          <h1 id="title" ref={heading} tabIndex={-1} aria-describedby={note ? "note" : undefined}>
            {title}
          </h1>
          <p id="note" role="status" className={page.step === "review" && !busy ? "irreversible" : undefined}>
            {note}
          </p>
        </div>
      </header>

      <div
        className="uninstall-body"
        key={cancelled ? "cancelled" : page.step}
        tabIndex={0}
        role="region"
        aria-labelledby="title"
        aria-busy={busy}
      >
        {page.step === "unavailable" && <Messages messages={[page.error]} />}
        {page.step === "result" && (
          <div role="alert">
            {page.finishError && <Messages messages={[page.finishError]} />}
            {page.errors.length > 0 && <Messages messages={page.errors} />}
          </div>
        )}
        {manifest && (page.step === "choose" || page.step === "review") && (
          <>
            {cancelled && <p className="uninstall-cancelled" role="status">{copy.cancelled}</p>}
            {page.step === "choose" && page.validation && <Messages messages={[page.validation]} />}
            {manifest.warnings.length > 0 && <Messages messages={manifest.warnings} />}
            {manifest.entries.length === 0 && <p>{copy.empty}</p>}
            <Entries
              copy={copy}
              entries={page.step === "review" ? chosen : manifest.entries}
              selected={selected}
              busy={busy}
              onChange={page.step === "choose" ? choose : undefined}
            />
            {page.step === "review" && hasFolders && (
              <label className="uninstall-confirm">
                <span>{copy.type} <strong className="data">{confirmation}</strong></span>
                <input
                  className="input data"
                  type="text"
                  autoComplete="off"
                  spellCheck={false}
                  disabled={busy}
                  aria-describedby="folder-warning"
                  value={page.text}
                  onChange={(event) => setPage({ ...page, text: event.currentTarget.value })}
                />
              </label>
            )}
          </>
        )}
      </div>

      <footer>
        <button className="button" disabled={busy} onClick={() => void finish(false)}>
          {page.step === "result" ? copy.stop : copy.cancel}
        </button>
        {page.step === "unavailable" && (
          <button className="button button-key" disabled={busy} onClick={() => void load()}>
            {copy.retry}
          </button>
        )}
        {page.step === "choose" && (chosen.length === 0 ? (
          <button className="button button-key" disabled={busy} onClick={() => void finish(true)}>
            <Icon name="shield" />{copy.keep}
          </button>
        ) : (
          <button className="button button-key" disabled={busy} onClick={() => setPage({ step: "review", text: "" })}>
            {copy.review} ({chosen.length})<Icon name="next" />
          </button>
        ))}
        {page.step === "review" && (
          <>
            <button className="button" disabled={busy} onClick={() => setPage({ step: "choose" })}>
              <Icon name="back" />{copy.back}
            </button>
            <button className="button button-danger" disabled={busy || !confirmed} onClick={() => void apply()}>
              <Icon name="delete" />{copy.remove}
            </button>
          </>
        )}
        {page.step === "result" && (
          <button className="button button-key" disabled={busy} onClick={() => void finish(true)}>
            {copy.proceed}
          </button>
        )}
      </footer>
    </main>
  );
}
