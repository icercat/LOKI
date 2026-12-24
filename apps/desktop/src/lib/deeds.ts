// What Loki did on the way to an answer, in a line for each. Read from the
// steps of a turn; the trace tells the same at full length.
import type { FileChange } from "../protocol/FileChange";
import type { ToolOutcome } from "../protocol/ToolOutcome";
import type { ToolRequest } from "../protocol/ToolRequest";
import type { TraceStep } from "../protocol/TraceStep";
import type { IconName } from "../ui/Icon";
import { explainTool } from "./explain";
import { nameOf } from "./files";

/** `asking` waits for the user, `stopped` never got to its end. */
export type DeedState = ToolOutcome | "running" | "asking" | "stopped";

export interface Deed {
  id: string;
  icon: IconName;
  verb: string;
  object: string;
  /** All of it, where `object` is only a part. */
  whole: string;
  isCode: boolean;
  change?: FileChange;
  state: DeedState;
}

/** Nothing anybody would look for afterwards. */
const TRIVIAL = new Set(["current_time", "play_action", "recall"]);

type Told = Pick<Deed, "verb" | "object"> & { isCode?: boolean };

function siteOf(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

const oneLine = (text: string) => text.replace(/\s+/g, " ").trim();

const TELL: Record<string, (detail: string, change?: FileChange) => Told> = {
  web_search: (detail) => ({ verb: "搜尋", object: detail }),
  read_web_page: (detail) => ({ verb: "讀", object: siteOf(detail) }),
  read_file: (detail) => ({ verb: "讀", object: nameOf(detail) }),
  look_at_picture: (detail) => ({ verb: "看圖片", object: nameOf(detail) }),
  list_folder: (detail) => ({ verb: "看資料夾", object: nameOf(detail.replace(/[\\/]+$/, "")) }),
  search_files: (detail) => ({ verb: "在資料夾找", object: `「${detail}」` }),
  write_file: (detail, change) => ({
    verb: change?.is_new === false ? "修改" : "新增",
    object: nameOf(change?.path ?? detail),
  }),
  edit_file: (detail, change) => ({ verb: "修改", object: nameOf(change?.path ?? detail) }),
  run_command: (detail) => ({ verb: "執行", object: oneLine(detail), isCode: true }),
};

function tell(call: ToolRequest, change?: FileChange): Omit<Deed, "id" | "state"> {
  const { icon, doing, detail } = explainTool(call);
  const told = TELL[call.name]?.(detail, change) ?? { verb: doing, object: oneLine(detail) };
  const isNew = change?.is_new === true;
  return {
    icon: change ? (isNew ? "fileAdd" : "fileEdit") : icon,
    isCode: false,
    ...told,
    whole: change?.path ?? detail,
    change,
  };
}

interface Now {
  /** The call that waits for the user. */
  askingId?: string;
  /** Nothing more will come. */
  isOver: boolean;
}

/** A long file is read piece by piece. To the user that is one step. */
function together(told: readonly Deed[], next: Deed): Deed[] {
  const last = told.at(-1);
  const isSame =
    last?.state === "done" &&
    next.icon === "file" &&
    last.icon === "file" &&
    last.whole === next.whole;
  // It keeps its identity, so that its line stays where it is.
  return isSame ? [...told.slice(0, -1), { ...next, id: last.id }] : [...told, next];
}

export function deedsOf(steps: readonly TraceStep[], { askingId, isOver }: Now): Deed[] {
  const outcomes = new Map<string, ToolOutcome>();
  for (const { detail } of steps) {
    if (detail.kind === "tool_finished") outcomes.set(detail.call_id, detail.outcome);
  }
  const deeds = steps.flatMap(({ detail }): Deed[] => {
    if (detail.kind !== "tool_requested" || TRIVIAL.has(detail.call.name)) return [];
    const id = detail.call.call_id;
    const open: DeedState = isOver ? "stopped" : id === askingId ? "asking" : "running";
    return [{ id, ...tell(detail.call, detail.change), state: outcomes.get(id) ?? open }];
  });
  return deeds.reduce(together, []);
}

/** What to add when it did not simply work. */
export const DEED_NOTES: Partial<Record<DeedState, string>> = {
  failed: "沒有成功",
  denied: "你沒有允許",
  blocked: "審查沒有通過",
  stopped: "沒有做完",
};
