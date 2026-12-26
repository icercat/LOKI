import type { DreamReport } from "../protocol/DreamReport";
import type { Answer } from "../protocol/Answer";
import type { ErrorKind } from "../protocol/ErrorKind";
import type { ModelState } from "../protocol/ModelState";
import type { Risk } from "../protocol/Risk";
import type { Stage } from "../protocol/Stage";
import type { ToolOutcome } from "../protocol/ToolOutcome";
import type { ToolRequest } from "../protocol/ToolRequest";
import type { Verdict } from "../protocol/Verdict";
import type { IconName } from "../ui/Icon";

interface Explanation {
  title: string;
  fix: string;
}

/** Every failure names its cause and what to do next. */
export const TURN_ERRORS: Record<ErrorKind, Explanation> = {
  unreachable: { title: "連不到模型服務", fix: "確認服務已啟動，網址正確" },
  unauthorized: { title: "模型服務不接受這次登入", fix: "在設定的「模型」重新登入，或更換金鑰" },
  rate_limited: { title: "用量達到服務的上限", fix: "稍候再重試，或在設定中更換模型" },
  timed_out: { title: "模型太久沒有回應", fix: "模型可能仍在載入，稍候再重試" },
  unpaid: { title: "模型服務的餘額不足", fix: "到服務的網站儲值，或在設定中更換模型。有訂閱方案時，確認填的是方案專用的網址" },
  tools_unsupported: { title: "模型不支援工具", fix: "在設定中更換模型" },
  rejected: { title: "模型服務拒絕這次請求", fix: "過程的「回應」有服務回傳的原因" },
  invalid_response: { title: "模型沒有傳回可用的內容", fix: "重試，或在設定中更換模型" },
  interrupted: { title: "回覆中途斷線", fix: "已收到的文字保留在上方" },
  message_too_long: { title: "訊息超過模型的長度上限", fix: "縮短內容，分成幾則送出" },
  context_failed: { title: "無法整理先前的對話", fix: "重試，或開啟新對話" },
  host_failed: { title: "主機無法儲存這則回覆", fix: "檢查磁碟空間後重試" },
  host_stopped: { title: "Loki 在回覆完成前關閉", fix: "已收到的文字保留在上方" },
};

export const STAGES: Record<Stage, string> = {
  queue: "排隊時",
  context: "讀取對話時",
  model: "等待模型時",
  stream: "回覆途中",
  tool: "使用工具時",
};

interface ToolWords {
  icon: IconName;
  /** While it runs, and as a heading in the trace. */
  doing: string;
  /** The question, for tools that ask first. */
  ask?: string;
  /** Which argument to show. */
  shows?: string;
  /** Shown where that one is missing. */
  orElse?: string;
}

/** The tool whose card shows a command. A change to a file has one too. */
export const COMMAND = "run_command";

/** The tool whose card shows a picture of the screen. */
export const SCREEN = "look_at_screen";

const TOOLS: Record<string, ToolWords> = {
  current_time: { icon: "clock", doing: "查看時間" },
  remember: { icon: "memory", doing: "記住", shows: "text" },
  recall: { icon: "search", doing: "搜尋記憶", shows: "query" },
  forget: { icon: "delete", doing: "刪除記憶", ask: "刪除這則記憶？", shows: "text" },
  play_action: { icon: "character", doing: "做動作", shows: "action" },
  read_web_page: { icon: "web", doing: "讀取網頁", ask: "讀取這個網頁？", shows: "url" },
  list_folder: { icon: "folder", doing: "查看資料夾", shows: "path" },
  read_file: { icon: "file", doing: "讀取檔案", shows: "path" },
  search_files: { icon: "folderSearch", doing: "在資料夾中找", shows: "text", orElse: "name" },
  look_at_picture: { icon: "file", doing: "看圖片", shows: "path" },
  [SCREEN]: { icon: "eye", doing: "看螢幕", ask: "看你的螢幕？", shows: "question" },
  web_search: { icon: "search", doing: "搜尋網路", shows: "question" },
  write_file: { icon: "fileAdd", doing: "寫入檔案", ask: "寫入這個檔案？", shows: "path" },
  edit_file: { icon: "fileEdit", doing: "修改檔案", ask: "修改這個檔案？", shows: "path" },
  [COMMAND]: { icon: "terminal", doing: "執行指令", ask: "執行這個指令？", shows: "command" },
};

export function explainTool({ name, arguments: values }: ToolRequest) {
  if (name.startsWith("mcp_") || name.startsWith("skill_")) {
    const mcp = name.startsWith("mcp_");
    const doing = mcp ? "呼叫外部工具" : "讀取技能內容";
    return { icon: "tool" as const, doing, ask: `允許這次${doing}「${name}」？`,
      detail: JSON.stringify(values, null, 2), folder: "", reason: "" };
  }
  const words = TOOLS[name] ?? { icon: "tool" as const, doing: name };
  const given = values && typeof values === "object" && !Array.isArray(values) ? values : {};
  const value = (words.shows && given[words.shows]) || (words.orElse && given[words.orElse]);
  const text = (name: string) => {
    const it = given[name];
    return typeof it === "string" ? it.trim() : "";
  };
  return {
    ...words,
    ask: words.ask ?? `執行「${words.doing}」？`,
    detail: typeof value === "string" ? value : words.shows ? JSON.stringify(values) : "",
    reason: text("reason"),
    folder: text("folder"),
  };
}

export const OUTCOMES: Record<ToolOutcome, string> = {
  done: "完成",
  failed: "失敗",
  denied: "未允許",
  blocked: "審查沒有通過",
};

/** Why a command is asked about every time. */
export const RISKS: Record<Risk, string> = {
  deletes: "可能刪除或覆蓋檔案",
  admin: "可能更改系統設定",
  installs: "可能安裝或移除軟體",
  network: "可能透過網路傳送或下載資料",
  secrets: "可能讀取金鑰或密碼",
  hidden: "有一部分內容無法從指令看出來",
  own: "可能動到 Loki 自己的資料",
  unfamiliar: "不在常用指令清單中",
};

export const VERDICTS: Record<Verdict, string> = {
  allow: "可以執行",
  ask: "交給你決定",
  deny: "不可執行",
};

export const ANSWERS: Record<Answer, string> = {
  no: "不允許",
  once: "允許一次",
  lasting: "允許 15 分鐘",
  standing: "在 15 分鐘的允許內",
};

export const MODEL_STATES: Record<ModelState, string> = {
  ready: "可用",
  model_missing: "找不到模型",
  unreachable: "連不上",
  unauthorized: "需要登入",
};

const REFUSALS: Record<string, Explanation> = {
  unauthorized: { title: "主機不認得這台裝置", fix: "在主機上重新新增裝置，貼上新的權杖" },
  version_mismatch: { title: "版本與主機不同", fix: "兩邊更新到相同版本" },
  bad_address: { title: "主機位址不正確", fix: "在設定中修改位址" },
};

export function explainRefusal(code: string): Explanation {
  return REFUSALS[code] ?? { title: "主機拒絕連線", fix: "在設定中檢查主機位址與權杖" };
}

/** The host's reasons for not taking a file, and those of the way there. */
const FILE_PROBLEMS: Record<string, string> = {
  offline: "連線中斷，請重新加入",
  timeout: "主機沒有回應，請重新加入",
  not_found: "這段對話已刪除",
  unavailable: "主機的版本太舊，不能接收檔案",
  too_large: "檔案太大，或這段對話的附件已經超過 200 MB",
  too_many: "這段對話的附件已滿，請開新對話",
  inbox_full: "所有對話的附件已滿 2 GB，請先刪除舊對話",
};
export const explainFileProblem = (code: string): string =>
  FILE_PROBLEMS[code] ?? "主機沒有收下，請重新加入";

/** What a dream did, in one sentence. `null` when it changed nothing. */
export function dreamWords({ added, merged, conflicts }: DreamReport): string | null {
  const parts = [
    added > 0 && `記下 ${added} 件事`,
    merged > 0 && `合併了 ${merged} 組重複的記憶`,
    conflicts > 0 && `發現 ${conflicts} 處互相矛盾`,
  ].filter(Boolean);
  return parts.length > 0 ? parts.join("，") : null;
}
