import { type ChangeEvent, type ReactNode, useEffect, useId, useRef, useState } from "react";
import { BUILTIN_TOOLS } from "../../lib/builtinTools";
import { useLoki } from "../../state/store";
import { Icon } from "../../ui/Icon";
import { serverCall } from "./HostForms";
import { type Catalog, type Mcp, type RemoteTool, type Skill, parseToolImport, readToolFiles } from "./toolImport";
import "../../styles/tools.css";

type Snapshot = { revision: string; catalog: Catalog; available: boolean };
type ServerDraft = Mcp & { discovered?: RemoteTool[] };
type Draft = { skills: Skill[]; servers: ServerDraft[] };
const MAX_SKILLS = 16;
const MAX_SERVERS = 8;
const MAX_TOOLS = 16;
const encoder = new TextEncoder();
const nameRule = "名稱須以小寫英文字母開頭，限 1 至 24 個小寫英文字母、數字、底線或連字號。";

function explain(error: unknown, fallback: string) {
  if (error && typeof error === "object" && "code" in error) {
    if (error.code === "offline") return "目前未連線，請連上主機後重試。";
    if (error.code === "timeout") return "主機回應逾時，請稍後再試。";
    if (error.code === "forbidden") return "這台裝置沒有管理工具的權限。";
  }
  const message = error instanceof Error ? error.message : typeof error === "string" ? error : "";
  if (message.includes("不支援這個操作")) return "請先將主機更新到 Loki 0.3.17 或更新版本，重新連線後即可管理工具。";
  return message || fallback;
}

function issue(entry: Skill | Mcp, names: string[]): string {
  if (!/^[a-z][a-z0-9_-]{0,23}$/.test(entry.name)) return nameRule;
  if (names.indexOf(entry.name) !== names.lastIndexOf(entry.name)) return "名稱重複，請改用其他名稱。";
  if ("body" in entry) {
    if (!entry.description.trim() || [...entry.description].length > 300) return "技能說明須為 1 至 300 個字。";
    if (!entry.body.trim()) return "請填寫技能的 Markdown 內容。";
    if (encoder.encode(entry.body).length > 16_384) return "技能內容超過 16 KiB，請縮短後再儲存。";
    if (/[\u0000-\u0008\u000b\u000c\u000e-\u001f\ud800-\udfff]/u.test(entry.description + entry.body)) {
      return "技能包含無效的文字或控制字元。";
    }
  } else {
    if (!entry.url) return "請填寫 MCP 伺服器網址。";
    // Use the importer's endpoint policy for typed URLs too, without sending anything.
    try {
      parseToolImport(JSON.stringify({ servers: [{ name: entry.name, url: entry.url }] }));
    } catch (error) {
      return explain(error, "請檢查 MCP 伺服器網址。");
    }
    if (entry.enabled && !entry.tools.length) return "請至少選擇一項工具，或停用這個伺服器。";
  }
  return "";
}

function merge(current: Draft, incoming: Catalog): Draft {
  if (current.skills.length + incoming.skills.length > MAX_SKILLS) throw new Error("最多可加入 16 個技能。");
  if (current.servers.length + incoming.servers.length > MAX_SERVERS) throw new Error("最多可加入 8 個 MCP 伺服器。");
  const taken = new Set([...current.skills, ...current.servers].map(item => item.name));
  for (const { name } of [...incoming.skills, ...incoming.servers]) {
    if (taken.has(name)) throw new Error("已有同名項目「" + name + "」。請先重新命名，這次未匯入任何項目。");
    taken.add(name);
  }
  return {
    skills: [...current.skills, ...incoming.skills.map(skill => ({ ...skill, enabled: false }))],
    servers: [...current.servers, ...incoming.servers.map(({ name, url }) => ({ name, url, enabled: false, tools: [] }))],
  };
}

interface EntryProps {
  kind: string;
  name: string;
  summary: string;
  enabled: boolean;
  canEnable: boolean;
  expanded: boolean;
  problem: string;
  edit(): void;
  toggle(): void;
  remove(): void;
  children: ReactNode;
}

function Entry({ kind, name, summary, enabled, canEnable, expanded, problem, edit, toggle, remove, children }: EntryProps) {
  const id = useId();
  const label = kind + " " + (name || "未命名");
  return (
    <div className="tools-entry">
      <div className="tools-line">
        <button type="button" className="tools-edit" aria-label={"編輯" + label}
          aria-expanded={expanded} aria-controls={id} onClick={edit}>
          <Icon name={expanded ? "down" : "next"} size={15} />
          <span>
            <bdi className="setting-name">{name || "未命名"}</bdi>
            <span className="setting-note">{summary}</span>
          </span>
        </button>
        <span className="setting-note" aria-hidden="true">{enabled ? "已啟用" : "停用"}</span>
        <button type="button" role="switch" className="switch" aria-label={"啟用" + label}
          aria-checked={enabled} disabled={!enabled && !canEnable} onClick={toggle} />
        <button type="button" className="icon-button" aria-label={"移除" + label} title="從草稿移除" onClick={remove}>
          <Icon name="delete" size={16} />
        </button>
      </div>
      <div id={id} hidden={!expanded}>
        {expanded && <div className="tools-editor">{children}</div>}
      </div>
      {problem && <p className="settings-error tools-issue">{problem}</p>}
    </div>
  );
}

function SkillFields({ skill, change }: { skill: Skill; change(value: Skill): void }) {
  const bytes = encoder.encode(skill.body).length;
  return (
    <>
      <label className="field">
        <span className="field-label">技能名稱</span>
        <input className="input data" value={skill.name} autoFocus spellCheck={false} placeholder="meeting-notes"
          onChange={e => change({ ...skill, name: e.target.value })} />
      </label>
      <label className="field">
        <span className="field-label">技能說明</span>
        <textarea className="input area" rows={2} value={skill.description}
          placeholder="說明何時該使用這個技能" onChange={e => change({ ...skill, description: e.target.value })} />
      </label>
      <label className="field">
        <span className="field-label">技能內容（Markdown）</span>
        <textarea className="input area data" rows={6} value={skill.body} spellCheck={false}
          placeholder="寫下處理步驟與回覆格式" onChange={e => change({ ...skill, body: e.target.value })} />
      </label>
      <div className="setting-note tools-count">說明 {[...skill.description].length} / 300 字 · 內容 {bytes.toLocaleString("zh-TW")} / 16,384 位元組</div>
    </>
  );
}

interface ServerFieldsProps {
  server: ServerDraft;
  total: number;
  canDiscover: boolean;
  discovering: boolean;
  change(value: ServerDraft): void;
  discover(): void;
}

function ServerFields({ server, total, canDiscover, discovering, change, discover }: ServerFieldsProps) {
  const choices = server.discovered ?? server.tools;
  return (
    <>
      <label className="field">
        <span className="field-label">伺服器名稱</span>
        <input className="input data" value={server.name} autoFocus spellCheck={false} placeholder="calendar"
          onChange={e => change({ ...server, name: e.target.value })} />
      </label>
      <label className="field">
        <span className="field-label">MCP 網址</span>
        <input className="input data" type="url" value={server.url} spellCheck={false} autoComplete="off"
          placeholder="https://example.com/mcp"
          onChange={e => change({ name: server.name, url: e.target.value, enabled: false, tools: [] })} />
      </label>
      <div className="settings-actions">
        <button type="button" className="button button-small" disabled={!canDiscover} onClick={discover}>
          <Icon name="search" size={15} />{discovering ? "探索中…" : "探索工具"}
        </button>
          <span className="setting-note">按下後，主機才會連線取得清單。更改網址會清除選取並停用。</span>
      </div>
      {server.discovered && !choices.length && <p className="setting-note">這個伺服器沒有提供工具。</p>}
      {choices.length > 0 && (
        <fieldset className="tools-choices">
          <legend className="field-label">選擇提供給模型的工具（全部伺服器共 {total} / 16 項）</legend>
          {choices.map(tool => {
            const checked = server.tools.some(item => item.name === tool.name);
            return (
              <label key={tool.name} className="tools-choice">
                <input type="checkbox" aria-label={tool.name} checked={checked} disabled={!checked && total >= MAX_TOOLS}
                  onChange={() => {
                    const tools = checked ? server.tools.filter(item => item.name !== tool.name) : [...server.tools, tool];
                    change({ ...server, discovered: choices, tools, enabled: server.enabled && tools.length > 0 });
                  }} />
                <span>
                  <bdi className="data">{tool.name}</bdi>
                  <span className="setting-note">{tool.description}</span>
                </span>
              </label>
            );
          })}
        </fieldset>
      )}
    </>
  );
}

function BuiltinTools() {
  return (
    <section className="settings-section tools-panel" aria-labelledby="builtin-tools-heading">
      <h3 className="settings-heading" id="builtin-tools-heading">內建工具</h3>
      <p className="setting-note">內建工具無法在這裡編輯或移除。實際可用項目依主機設定、模型與裝置而定。</p>
      <details className="rows tools-builtins" open>
        <summary className="setting-name">
          用途與識別碼 <span className="setting-note tools-count">{BUILTIN_TOOLS.length} 項 · 唯讀</span>
        </summary>
        <dl tabIndex={0} aria-label="內建工具清單">
          {BUILTIN_TOOLS.map(({ name, label, description }) => (
            <div key={name}>
              <dt className="setting-name">{label} <code className="setting-note data">{name}</code></dt>
              <dd className="setting-note">{description}</dd>
            </div>
          ))}
        </dl>
      </details>
    </section>
  );
}

export function ToolsSection() {
  const session = useLoki(state => state.session);
  const welcome = useLoki(state => state.welcome);
  const canManage = session?.mode === "embedded" || (session?.mode === "remote" && welcome?.can_configure === true);
  const host = welcome?.host_name;
  // Never carry unpublished entries over to a different host.
  const editorKey = JSON.stringify([session?.mode, session?.url, host]);
  return (
    <>
      <BuiltinTools />
      <section className="settings-section tools-panel" aria-labelledby="tools-heading">
        <div className="settings-headline">
          <h3 className="settings-heading" id="tools-heading">自訂技能與 MCP</h3>
          {canManage && host && <span className="setting-note">主機 · <bdi>{host}</bdi></span>}
        </div>
        {canManage ? (
          <ToolsEditor key={editorKey} host={host || "目前主機"} />
        ) : (
          <p className="setting-note">管理自訂技能與 MCP 需要主機的設定權限。</p>
        )}
      </section>
    </>
  );
}

function ToolsEditor({ host }: { host: string }) {
  const [saved, setSaved] = useState<Snapshot | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [editing, setEditing] = useState("");
  const [paste, setPaste] = useState<string | null>(null);
  const [working, setWorking] = useState<"read" | "save" | "import" | "discover" | null>("read");
  const [notice, setNotice] = useState("");
  const [problem, setProblem] = useState("");
  const [attempt, retry] = useState(0);
  const files = useRef<HTMLInputElement>(null);
  const folder = useRef<HTMLInputElement>(null);

  useEffect(() => {
    let current = true;
    void serverCall<Snapshot>("tools_read").then(
      snapshot => { if (current) setSaved(snapshot); },
      error => { if (current) setProblem(explain(error, "無法讀取主機的工具設定。")); },
    ).finally(() => { if (current) setWorking(null); });
    return () => { current = false; };
  }, [attempt]);

  const reload = () => {
    if ((draft || paste) && !window.confirm("重新讀取會放棄未儲存的變更，確定繼續嗎？")) return;
    setWorking("read");
    setSaved(null);
    setDraft(null);
    setPaste(null);
    setEditing("");
    setProblem("");
    setNotice("");
    retry(attempt + 1);
  };

  if (!saved) return problem ? (
    <div className="settings-actions">
      <p role="alert" className="settings-error">{problem}</p>
      <button type="button" className="button button-small" onClick={reload}>重新讀取</button>
    </div>
  ) : <p className="setting-note" role="status">正在讀取自訂工具設定…</p>;

  const catalog: Draft = draft ?? saved.catalog;
  const { skills, servers } = catalog;
  const total = servers.reduce((sum, server) => sum + server.tools.length, 0);
  const names = [...skills, ...servers].map(item => item.name);
  const skillIssues = skills.map(skill => issue(skill, names));
  const serverIssues = servers.map(server => issue(server, names));
  const invalid = skillIssues.some(Boolean) || serverIssues.some(Boolean) || total > MAX_TOOLS;
  const busy = working !== null;

  const edit = (next: Draft, open = editing) => {
    setDraft(next);
    setEditing(open);
    setProblem("");
    setNotice("");
  };

  const addImport = async (input: string | File[]) => {
    setWorking("import");
    setProblem("");
    setNotice("");
    try {
      const batch = typeof input === "string" ? parseToolImport(input, "mcp.json") : await readToolFiles(input);
      const first = batch.skills.length ? "skill-" + skills.length : "server-" + servers.length;
      edit(merge(catalog, batch), first);
      if (typeof input === "string") setPaste(null);
      setNotice("已匯入 " + (batch.skills.length + batch.servers.length) + " 個項目，全部停用。請檢查後再儲存。");
    } catch (error) {
      setProblem(explain(error, "無法匯入，請檢查檔案格式。"));
    } finally {
      setWorking(null);
    }
  };
  const pick = (event: ChangeEvent<HTMLInputElement>) => {
    const selected = Array.from(event.currentTarget.files ?? []);
    event.currentTarget.value = "";
    if (selected.length) void addImport(selected);
  };

  const discover = async (index: number, server: ServerDraft) => {
    if (!saved.available || busy || serverIssues[index]) return;
    setWorking("discover");
    setProblem("");
    setNotice("");
    try {
      const discovered = await serverCall<RemoteTool[]>("tools_discover", { url: server.url });
      if (new Set(discovered.map(tool => tool.name)).size !== discovered.length) {
        throw new Error("伺服器回傳重複的工具名稱，已保留原本的清單。");
      }
      const selected = new Set(server.tools.map(tool => tool.name));
      const tools = discovered.filter(tool => selected.has(tool.name));
      const next = { ...server, discovered, tools, enabled: server.enabled && tools.length > 0 };
      edit({ skills, servers: servers.map((item, i) => i === index ? next : item) });
      if (tools.length < selected.size) setNotice("部分已選工具不在新清單中，請重新檢查後再儲存。");
    } catch (error) {
      setProblem(explain(error, "無法取得工具清單，請確認主機能連線到這個網址。"));
    } finally {
      setWorking(null);
    }
  };

  const save = async () => {
    if (!draft || invalid || busy) return;
    setWorking("save");
    setProblem("");
    setNotice("");
    try {
      // Discovery results are for review only. Send just the selected schemas.
      const catalog: Catalog = {
        skills,
        servers: servers.map(({ name, url, enabled, tools }) => ({ name, url, enabled, tools })),
      };
      const snapshot = await serverCall<Snapshot>("tools_save", { previous: saved.revision, catalog });
      setSaved(snapshot);
      setDraft(null);
      setEditing("");
      setNotice("已儲存到「" + host + "」。");
    } catch (error) {
      setProblem(explain(error, "無法儲存到主機，已保留未儲存的變更。"));
    } finally {
      setWorking(null);
    }
  };

  return (
    <>
      <p className="setting-note tools-scope">
        匯入的項目會先加入草稿，儲存後才會套用到這台主機的所有裝置。主機每次讀取技能或呼叫 MCP 工具前都會請你核准。
      </p>
      {!saved.available && (
        <p className="tools-policy" role="status">主機尚未開放工具。可以整理清單，開放後才能探索或啟用。</p>
      )}

      <fieldset className="tools-content" disabled={busy}
        data-update-dirty={draft !== null || !!paste || working === "import" || working === "discover"}>
        <div className="tools-import">
          <p className="setting-name">匯入 SKILL.md 或 MCP 設定</p>
          <p className="setting-note">匯入只在本機讀取文字，不執行檔案中的程式碼，也不會連線。新項目預設停用。</p>
          <div className="settings-actions">
            <input hidden ref={files} aria-label="匯入檔案" type="file" accept=".md,.json" multiple onChange={pick} />
            <input hidden ref={folder} aria-label="匯入技能資料夾" type="file" webkitdirectory="" multiple onChange={pick} />
            <button className="button button-small" type="button" onClick={() => files.current?.click()}>
              <Icon name="fileAdd" size={15} />選擇檔案
            </button>
            <button className="button button-small" type="button" onClick={() => folder.current?.click()}>
              <Icon name="folder" size={15} />選擇技能資料夾
            </button>
            <button className="button button-small" type="button" aria-expanded={paste !== null}
              onClick={() => setPaste(paste === null ? "" : null)}>貼上 MCP JSON</button>
          </div>
          {paste !== null && (
            <div className="field">
              <label className="field">
                <span className="field-label">MCP JSON 設定</span>
                <textarea className="input area data" rows={5} spellCheck={false} value={paste}
                  placeholder={'{"mcpServers":{"calendar":{"url":"https://example.com/mcp"}}}'}
                  onChange={event => setPaste(event.target.value)} />
              </label>
              <p className="setting-note">支援 mcpServers 與 OpenClaw 的 mcp.servers。請先移除密碼、金鑰和啟動指令。</p>
              <div className="settings-actions">
                <button type="button" className="button button-small" disabled={!paste.trim()}
                  onClick={() => void addImport(paste)}>匯入到草稿</button>
                <button type="button" className="button button-small" onClick={() => setPaste(null)}>取消</button>
              </div>
            </div>
          )}
        </div>

        <section aria-labelledby="tools-skills">
          <div className="settings-headline">
            <h4 id="tools-skills" className="setting-name">技能 <span className="setting-note">{skills.length} / {MAX_SKILLS}</span></h4>
            <button type="button" className="button button-small" disabled={skills.length >= MAX_SKILLS} onClick={() =>
              edit({ skills: [...skills, { name: "", description: "", body: "", enabled: false }], servers }, "skill-" + skills.length)}>
              <Icon name="add" size={15} />新增技能
            </button>
          </div>
          {!skills.length && <p className="setting-note">用 Markdown 說明模型應在什麼時候、用什麼步驟處理任務。</p>}
          {!!skills.length && <div className="rows">
            {skills.map((skill, index) => {
              const key = "skill-" + index;
              const change = (next: Skill) => edit({ skills: skills.map((item, i) => i === index ? next : item), servers });
              return (
                <Entry key={key} kind="技能" name={skill.name} enabled={skill.enabled} expanded={editing === key}
                  summary={skill.description || "填寫技能說明與內容"} problem={skillIssues[index] ?? ""}
                  canEnable={saved.available && !skillIssues[index]}
                  edit={() => setEditing(editing === key ? "" : key)}
                  toggle={() => change({ ...skill, enabled: !skill.enabled })}
                  remove={() => edit({ skills: skills.filter((_, i) => i !== index), servers }, "")}>
                  <SkillFields skill={skill} change={change} />
                </Entry>
              );
            })}
          </div>}
        </section>

        <section aria-labelledby="tools-servers">
          <div className="settings-headline">
            <h4 id="tools-servers" className="setting-name">MCP 伺服器 <span className="setting-note">{servers.length} / {MAX_SERVERS}</span></h4>
            <button type="button" className="button button-small" disabled={servers.length >= MAX_SERVERS} onClick={() =>
              edit({ skills, servers: [...servers, { name: "", url: "", enabled: false, tools: [] }] }, "server-" + servers.length)}>
              <Icon name="add" size={15} />新增伺服器
            </button>
          </div>
          <p className="setting-note">僅支援 Streamable HTTP。請用公開 HTTPS，或主機上的 HTTP 回送位址（如 localhost），不可包含帳密或金鑰。</p>
          <p className="setting-note tools-count">全部伺服器合計已選 {total} / {MAX_TOOLS} 項工具。先探索並勾選工具，再啟用伺服器。</p>
          {total >= MAX_TOOLS && <p className="setting-note">已達上限，請先取消勾選其他工具。</p>}
          {!!servers.length && <div className="rows">
            {servers.map((server, index) => {
              const key = "server-" + index;
              const change = (next: ServerDraft) => edit({ skills, servers: servers.map((item, i) => i === index ? next : item) });
              return (
                <Entry key={key} kind="伺服器" name={server.name} enabled={server.enabled} expanded={editing === key}
                  summary={server.tools.length ? "已選 " + server.tools.length + " 項工具" : "尚未選擇工具"}
                  problem={serverIssues[index] ?? ""} canEnable={saved.available && !serverIssues[index] && server.tools.length > 0}
                  edit={() => setEditing(editing === key ? "" : key)}
                  toggle={() => change({ ...server, enabled: !server.enabled })}
                  remove={() => edit({ skills, servers: servers.filter((_, i) => i !== index) }, "")}>
                  <ServerFields server={server} total={total} change={change} canDiscover={saved.available && !serverIssues[index]}
                    discovering={working === "discover"} discover={() => void discover(index, server)} />
                </Entry>
              );
            })}
          </div>}
        </section>
      </fieldset>
      <div className="tools-save">
        <div className="tools-feedback" aria-live="polite">
          {problem ? <p className="settings-error" role="alert">{problem}</p> : (
            <p className="setting-note">{working === "import" ? "正在讀取檔案…" : notice ||
              (invalid ? "請修正上方設定後再儲存。" : draft ? "變更尚未儲存" : "已與主機同步")}</p>
          )}
        </div>
        <div className="settings-actions">
          <button type="button" className="button button-small" disabled={busy} onClick={reload}>重新讀取</button>
          <button type="button" className="button button-key" disabled={!draft || busy || invalid}
            onClick={() => void save()}>{working === "save" ? "儲存中…" : "儲存到主機"}</button>
        </div>
      </div>
    </>
  );
}
