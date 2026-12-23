import type { ErrorKind } from "../protocol/ErrorKind";
import type { ModelState } from "../protocol/ModelState";
import type { Stage } from "../protocol/Stage";
import type { ToolOutcome } from "../protocol/ToolOutcome";
import type { ToolRequest } from "../protocol/ToolRequest";
import type { IconName } from "../ui/Icon";

interface Explanation {
  title: string;
  fix: string;
}

/** Every failure names its cause and what to do next. */
export const TURN_ERRORS: Record<ErrorKind, Explanation> = {
  unreachable: { title: "連不到模型服務", fix: "確認服務已啟動，網址正確" },
  unauthorized: { title: "模型服務不接受這組金鑰", fix: "在設定中更換金鑰" },
  rate_limited: { title: "請求次數超過服務上限", fix: "稍候再重試" },
  timed_out: { title: "模型太久沒有回應", fix: "模型可能仍在載入，稍候再重試" },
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
}

const TOOLS: Record<string, ToolWords> = {
  current_time: { icon: "clock", doing: "查看時間" },
  remember: { icon: "memory", doing: "記住", shows: "text" },
  recall: { icon: "search", doing: "搜尋記憶", shows: "query" },
  forget: { icon: "delete", doing: "刪除記憶", ask: "刪除這則記憶？", shows: "text" },
  play_action: { icon: "character", doing: "做動作", shows: "action" },
  read_web_page: { icon: "web", doing: "讀取網頁", ask: "讀取這個網頁？", shows: "url" },
  list_folder: { icon: "folder", doing: "查看資料夾", shows: "path" },
  read_file: { icon: "file", doing: "讀取檔案", shows: "path" },
};

export function explainTool({ name, arguments: values }: ToolRequest) {
  const words = TOOLS[name] ?? { icon: "tool" as const, doing: name };
  const value =
    words.shows && values && typeof values === "object" && !Array.isArray(values)
      ? values[words.shows]
      : undefined;
  return {
    ...words,
    ask: words.ask ?? `執行「${words.doing}」？`,
    detail: typeof value === "string" ? value : words.shows ? JSON.stringify(values) : "",
  };
}

export const OUTCOMES: Record<ToolOutcome, string> = {
  done: "完成",
  failed: "失敗",
  denied: "未允許",
};

export const MODEL_STATES: Record<ModelState, string> = {
  ready: "可用",
  model_missing: "找不到模型",
  unreachable: "連不上",
  unauthorized: "金鑰無效",
};

const REFUSALS: Record<string, Explanation> = {
  unauthorized: { title: "主機不認得這台裝置", fix: "在主機上重新新增裝置，貼上新的權杖" },
  version_mismatch: { title: "版本與主機不同", fix: "兩邊更新到相同版本" },
  bad_address: { title: "主機位址不正確", fix: "在設定中修改位址" },
};

export function explainRefusal(code: string): Explanation {
  return REFUSALS[code] ?? { title: "主機拒絕連線", fix: "在設定中檢查主機位址與權杖" };
}
