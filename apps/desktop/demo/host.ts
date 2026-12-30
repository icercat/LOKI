import type { ClientEnvelope } from "../src/protocol/ClientEnvelope";
import type { Conversation } from "../src/protocol/Conversation";
import type { Device } from "../src/protocol/Device";
import type { FileChange } from "../src/protocol/FileChange";
import type { Question } from "../src/protocol/Question";
import type { ServerMessage } from "../src/protocol/ServerMessage";
import type { StepDetail } from "../src/protocol/StepDetail";
import type { TraceStep } from "../src/protocol/TraceStep";
import type { ToolOutcome } from "../src/protocol/ToolOutcome";
import type { ToolRequest } from "../src/protocol/ToolRequest";
import type { TurnStatus } from "../src/protocol/TurnStatus";
import type { TurnView } from "../src/protocol/TurnView";
import { dream, forget, type Kept, undo } from "./dreams";
import { pictureFor } from "./pictures";
import { fill, type Line, lineFor, MEMORIES, PAST, type Tool } from "./script";

const HOUR = 3_600_000;
const FIRST_WORD_MS = 420;
const PICTURE_MS = 1_200;
const REVIEW_MS = 1_100;
const DREAM_MS = 2_600;
/** For a part of a file, so that it can be seen on its way. */
const PART_MS = 220;
const TOOL_MS = 500;
const INBOX = "C:\\Users\\loki\\AppData\\Roaming\\Loki\\inbox";
const TRUST_MS = 15 * 60_000;
const MODEL = "qwen3.8:27b";
const newId = () => crypto.randomUUID();
const rest = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

export interface Peer {
  send(data: string): void;
  opened: string | null;
  isAvatar: boolean;
}

type Reply = "no" | "once" | "lasting";

type Scope = "commands" | "files";

interface Running {
  isStopped: boolean;
  /** Set while it works through its steps: ends it after the one at hand. */
  handOver: (() => void) | null;
  isHandedOver: boolean;
  answer: ((reply: Reply) => void) | null;
}

/** Answers from a script, but speaks the host's protocol like the real one. */
export class DemoHost {
  readonly peers = new Set<Peer>();
  private conversations: Conversation[] = [];
  private turns: TurnView[] = [];
  private readonly traces = new Map<string, TraceStep[]>();
  private readonly running = new Map<string, Running>();
  /** Until when something goes on without asking, by conversation and scope. */
  private readonly trusted = new Map<string, number>();
  private kept: Kept;
  private rememberRemarks = false;
  private devices: Device[] = [];

  constructor(isNew = false) {
    const memories = MEMORIES.map((text, index) => ({
      id: newId(),
      text,
      created_at: Date.now() - (index * 40 + 1) * HOUR,
    }));
    this.kept = { memories, changes: [] };
    if (isNew) return;
    for (const past of PAST) this.recount(past.title, Date.now() - past.ago * HOUR, past.said);
  }

  receive(peer: Peer, data: string): void {
    const { request_id, ...message } = JSON.parse(data) as ClientEnvelope;
    if (message.type === "picture.get") {
      void this.show(peer, request_id, message.data.src);
      return;
    }
    if (message.type === "file.add") {
      const { conversation_id, name, path } = message.data;
      const data = { path: path ?? `${INBOX}\\${conversation_id.slice(0, 8)}\\${name}` };
      setTimeout(() => peer.send(JSON.stringify({ v: 1, request_id, type: "file.added", data })), PART_MS);
      return;
    }
    const answer = this.handle(peer, message as ClientEnvelope);
    peer.send(JSON.stringify({ v: 1, request_id, ...answer }));
  }

  private async show(peer: Peer, request_id: ClientEnvelope["request_id"], src: string): Promise<void> {
    // As long as a site would take.
    await rest(PICTURE_MS);
    const picture = await pictureFor(src).catch(() => null);
    const answer: ServerMessage = picture
      ? { type: "picture", data: picture }
      : { type: "error", data: { code: "no_picture", message: "the picture cannot be shown" } };
    peer.send(JSON.stringify({ v: 1, request_id, ...answer }));
  }

  private handle(peer: Peer, message: ClientEnvelope): ServerMessage {
    switch (message.type) {
      case "hello":
        return { type: "welcome", data: { host_name: "這台電腦", device_name: "這台電腦", owner: true, can_configure: false } };
      case "settings.form": {
        if (message.data.action !== "remark_memory") return missing();
        const value = message.data.value as { enabled: boolean } | null;
        if (value) this.rememberRemarks = value.enabled;
        return { type: "settings.form", data: { value: { enabled: this.rememberRemarks, available: true } } };
      }
      case "conversation.list":
        return { type: "conversation.list", data: { items: this.conversations } };
      case "conversation.open": {
        const conversation = this.conversations.find(({ id }) => id === message.data.id);
        if (!conversation) return missing();
        peer.opened = conversation.id;
        const { id } = conversation;
        const data = { conversation, turns: this.turnsOf(id), ...this.trustsOf(id) };
        return { type: "conversation.snapshot", data };
      }
      case "conversation.create":
        return this.create();
      case "conversation.delete":
        this.conversations = this.conversations.filter(({ id }) => id !== message.data.id);
        this.tell({ type: "conversation.removed", data: { id: message.data.id } });
        return { type: "ok" };
      case "turn.start":
        return this.begin(message.data.turn_id, message.data.conversation_id, message.data.text.trim());
      case "turn.retry":
        return this.again(message.data.turn_id, message.data.retry_of);
      case "turn.cancel":
        this.stop(message.data.turn_id);
        return { type: "ok" };
      case "turn.approve": {
        const { turn_id, allow, lasting } = message.data;
        this.running.get(turn_id)?.answer?.(allow ? (lasting ? "lasting" : "once") : "no");
        return { type: "ok" };
      }
      case "trust.end":
        this.endTrust(message.data.conversation_id);
        return { type: "ok" };
      case "turn.trace": {
        const { turn_id } = message.data;
        return { type: "turn.trace", data: { turn_id, steps: this.traces.get(turn_id) ?? [] } };
      }
      case "memory.list": {
        const { memories, changes } = this.kept;
        const data = { items: [...memories], exchanges: this.turns.length, source: "lexical", changes: [...changes], can_dream: true };
        return { type: "memory.list", data };
      }
      case "memory.remove":
        this.kept = forget(this.kept, message.data.id);
        return { type: "ok" };
      case "dream.start":
        void this.dream();
        return { type: "ok" };
      case "dream.undo":
        this.kept = undo(this.kept, message.data.change_id);
        return { type: "ok" };
      case "activity.watch":
        peer.isAvatar = true;
        return { type: "ok" };
      case "status.get":
        return status();
      case "device.list":
        return { type: "device.list", data: { items: this.devices } };
      case "device.add": {
        const device: Device = { id: newId(), name: message.data.name, created_at: Date.now(), last_seen_at: null, online: false };
        this.devices = [...this.devices, device];
        return { type: "device.added", data: { device, token: "example-token-for-this-demo" } };
      }
      case "device.revoke":
        this.devices = this.devices.filter(({ id }) => id !== message.data.id);
        return { type: "ok" };
      case "screen.offer":
        return { type: "ok" };
      default:
        return { type: "error", data: { code: "unavailable", message: "not in the demo" } };
    }
  }

  private async dream(): Promise<void> {
    await rest(DREAM_MS);
    const { report, ...kept } = dream(this.kept);
    this.kept = kept;
    this.tell({ type: "dreamt", data: { report } });
  }

  private turnsOf(id: string): TurnView[] {
    return this.turns
      .filter(({ conversation_id }) => conversation_id === id)
      .sort((a, b) => a.position - b.position || a.attempt - b.attempt);
  }

  private tell(message: ServerMessage, conversation?: string): void {
    const data = JSON.stringify({ v: 1, ...message });
    for (const peer of this.peers) {
      const isWanted = !conversation || peer.opened === conversation || (peer.isAvatar && message.type !== "turn.step");
      if (isWanted) peer.send(data);
    }
  }

  private create(): ServerMessage {
    const unused = this.conversations.find(({ title }) => !title);
    const now = Date.now();
    const conversation = unused ?? { id: newId(), title: "", created_at: now, updated_at: now };
    if (!unused) this.conversations = [conversation, ...this.conversations];
    const message: ServerMessage = { type: "conversation.changed", data: { conversation } };
    this.tell(message);
    return message;
  }

  private begin(id: string, conversationId: string, text: string): ServerMessage {
    const known = this.turns.find((turn) => turn.id === id);
    if (known) return { type: "turn.status", data: { turn: known } };
    const conversation = this.conversations.find((item) => item.id === conversationId);
    if (!conversation) return missing();
    const next = { ...conversation, title: conversation.title || titleFrom(text), updated_at: Date.now() };
    this.conversations = [next, ...this.conversations.filter((item) => item.id !== next.id)];
    this.tell({ type: "conversation.changed", data: { conversation: next } });
    const position = (this.turnsOf(conversationId).at(-1)?.position ?? -1) + 1;
    return this.launch(newTurn(id, conversationId, text, position, 1));
  }

  private again(id: string, retryOf: string): ServerMessage {
    const old = this.turns.find((turn) => turn.id === retryOf);
    if (!old) return missing();
    return this.launch(newTurn(id, old.conversation_id, old.user_text, old.position, old.attempt + 1));
  }

  private launch(turn: TurnView): ServerMessage {
    this.turns = [...this.turns, turn];
    const { conversation_id } = turn;
    const busy = [...this.running].find(([id]) => this.turn(id).conversation_id === conversation_id)?.[1];
    this.running.set(turn.id, { isStopped: false, isHandedOver: false, handOver: null, answer: null });
    void this.play(turn.id, busy);
    return { type: "turn.status", data: { turn } };
  }

  private turn(id: string): TurnView {
    return this.turns.find((turn) => turn.id === id) as TurnView;
  }

  private change(id: string, values: Partial<TurnView>): void {
    const turn = { ...this.turn(id), ...values };
    this.turns = this.turns.map((item) => (item.id === id ? turn : item));
    this.tell({ type: "turn.status", data: { turn } }, turn.conversation_id);
  }

  private step(id: string, detail: StepDetail, at?: number): void {
    const turn = this.turn(id);
    const steps = this.traces.get(id) ?? [];
    const step: TraceStep = { turn_id: id, seq: steps.length, elapsed_ms: at ?? Date.now() - turn.created_at, detail };
    this.traces.set(id, [...steps, step]);
    this.tell({ type: "turn.step", data: { conversation_id: turn.conversation_id, step } }, turn.conversation_id);
  }

  private stop(id: string): void {
    const running = this.running.get(id);
    if (!running || running.isStopped) return;
    running.isStopped = true;
    running.answer?.("no");
    this.running.delete(id);
    this.step(id, { kind: "cancelled", stage: "stream", reasoning: "" });
    this.change(id, { status: "cancelled", pending: null, finished_at: Date.now() });
  }

  /** What is being worked on ends after its step, and the new message goes on. */
  private async takeOver(busy: Running | undefined): Promise<void> {
    if (!busy?.handOver) return;
    const { handOver } = busy;
    busy.isHandedOver = true;
    busy.answer?.("no");
    await new Promise<void>((resolve) => {
      busy.handOver = () => {
        handOver();
        resolve();
      };
    });
  }

  /** Every step in turn, until one is refused or somebody has more to say. */
  private async work(id: string, line: Line, running: Running): Promise<ToolOutcome | "handed over"> {
    const tools = line.tools ?? (line.tool ? [line.tool] : []);
    if (line.tools) running.handOver = () => undefined;
    let outcome: ToolOutcome = "done";
    for (const [at, tool] of tools.entries()) {
      if (at > 0) {
        this.change(id, { status: "calling_model" });
        await rest(FIRST_WORD_MS);
      }
      if (running.isStopped) return "denied";
      outcome = await this.useTool(id, line, tool, running);
      if (running.isHandedOver) return "handed over";
      if (outcome !== "done" || running.isStopped) break;
    }
    running.handOver = null;
    return outcome;
  }

  private async play(id: string, busy?: Running): Promise<void> {
    const running = this.running.get(id) as Running;
    const line = lineFor(this.turn(id).user_text);
    await rest(30);
    await this.takeOver(busy);
    if (running.isStopped) return;
    this.step(id, { kind: "received", device: "這台電腦" });
    this.prepare(id);
    this.change(id, { status: "calling_model" });
    await rest(FIRST_WORD_MS);
    if (running.isStopped) return;
    const outcome = await this.work(id, line, running);
    if (running.isStopped) return;
    if (outcome === "handed over") {
      this.running.delete(id);
      this.finish(id, line);
      running.handOver?.();
      return;
    }
    if (line.remembers && outcome === "done") this.remember(this.turn(id).user_text);
    const refused = outcome === "blocked" ? line.blocked : line.denied;
    await this.speak(id, line, outcome === "done" ? line.reply : (refused ?? line.reply), running);
  }

  private prepare(id: string, at?: number): void {
    const { user_text } = this.turn(id);
    const items = this.kept.memories.slice(0, 2).map(({ text, created_at }) => ({ text, score: 0.62, created_at }));
    if (items.length) this.step(id, { kind: "memory_recalled", source: "lexical", items, error: null }, at);
    this.step(id, { kind: "context_built", included: 2, omitted: 0, estimated_tokens: 1_240, budget_tokens: 30_720 }, at);
    const body = { model: MODEL, messages: [{ role: "system", content: "You are Loki." }, { role: "user", content: user_text }] };
    this.step(id, { kind: "model_called", slot: "openai_compatible", model: MODEL, endpoint: "http://127.0.0.1:11434/v1/chat/completions", body }, at);
  }

  private trustLeft(conversation: string, scope: Scope): number | null {
    const left = (this.trusted.get(`${scope}/${conversation}`) ?? 0) - Date.now();
    return left > 0 ? left : null;
  }

  private trustsOf(conversation: string) {
    return {
      trusted_ms: this.trustLeft(conversation, "commands"),
      files_ms: this.trustLeft(conversation, "files"),
    };
  }

  private tellTrust(conversation_id: string): void {
    const data = { conversation_id, ...this.trustsOf(conversation_id) };
    this.tell({ type: "trust.changed", data }, conversation_id);
  }

  private trust(conversation_id: string, scope: Scope): void {
    this.trusted.set(`${scope}/${conversation_id}`, Date.now() + TRUST_MS);
    this.tellTrust(conversation_id);
  }

  private endTrust(conversation_id: string): void {
    this.trusted.delete(`commands/${conversation_id}`);
    this.trusted.delete(`files/${conversation_id}`);
    this.tellTrust(conversation_id);
  }

  private async useTool(id: string, line: Line, tool: Tool, running: Running): Promise<ToolOutcome> {
    const { change } = tool;
    const message = this.turn(id).user_text;
    const values = Object.entries(tool.arguments).map(([key, value]) => [key, fill(value, message)]);
    const call = { call_id: newId(), name: tool.name, arguments: Object.fromEntries(values) as Record<string, string> };
    this.step(id, { kind: "tool_requested", call, needs_approval: tool.asks, ...(change && { change }) });
    const outcome = !tool.asks
      ? "done"
      : change
        ? await this.permitChange(id, call, change, running)
        : await this.permit(id, line, call, running);
    if (running.isStopped) return "denied";
    this.change(id, { status: "running_tool", pending: null });
    await rest(outcome === "done" ? (tool.takes ?? TOOL_MS) : 60);
    if (running.isStopped) return "denied";
    const output = {
      done: fill(tool.output, message),
      denied: "the user did not allow this",
      blocked: line.review?.why ?? "",
      failed: "",
    }[outcome];
    this.step(id, { kind: "tool_finished", call_id: call.call_id, outcome, output });
    return outcome;
  }

  /** Only the user looks at a change to a file. */
  private async permitChange(id: string, call: ToolRequest, change: FileChange, running: Running): Promise<ToolOutcome> {
    const { conversation_id } = this.turn(id);
    const { call_id } = call;
    if (this.trustLeft(conversation_id, "files") !== null) {
      this.step(id, { kind: "tool_answered", call_id, answer: "standing", device: "" });
      return "done";
    }
    const answered = new Promise<Reply>((resolve) => {
      running.answer = resolve;
    });
    const pending: Question = { ...call, risk: null, doubt: null, may_last: true, change };
    this.change(id, { status: "awaiting_approval", pending });
    const reply = await answered;
    running.answer = null;
    if (running.isStopped) return "denied";
    this.step(id, { kind: "tool_answered", call_id, answer: reply, device: "這台電腦" });
    if (reply === "lasting") this.trust(conversation_id, "files");
    return reply === "no" ? "denied" : "done";
  }

  /** The user and the reviewer look at the same time; a refusal by either ends it. */
  private async permit(id: string, line: Line, call: ToolRequest, running: Running): Promise<ToolOutcome> {
    const { review } = line;
    const { call_id } = call;
    const { conversation_id } = this.turn(id);
    const mayLast = review !== undefined && !review.risk;
    const judge = async () => {
      await rest(REVIEW_MS);
      if (!review || running.isStopped) return;
      this.step(id, { kind: "tool_reviewed", call_id, verdict: review.verdict, why: review.why, reviewer: MODEL });
    };
    if (mayLast && this.trustLeft(conversation_id, "commands") !== null) {
      this.change(id, { status: "reviewing" });
      await judge();
      if (!running.isStopped) this.step(id, { kind: "tool_answered", call_id, answer: "standing", device: "" });
      return "done";
    }
    const question: Question = { ...call, risk: review?.risk ?? null, doubt: null, may_last: mayLast };
    const answered = new Promise<Reply>((resolve) => {
      running.answer = resolve;
    });
    this.change(id, { status: "awaiting_approval", pending: question });
    const judged = review && judge();
    const isBlocked = review?.verdict === "deny";
    const first = await Promise.race([answered, ...(judged ? [judged.then(() => "judged" as const)] : [])]);
    if (first === "judged" && review?.verdict === "ask" && running.answer) {
      this.change(id, { pending: { ...question, doubt: review.why } });
    }
    const reply = first === "judged" ? (isBlocked ? null : await answered) : first;
    running.answer = null;
    if (reply === null) return "blocked";
    if (running.isStopped) return "denied";
    this.step(id, { kind: "tool_answered", call_id, answer: reply, device: "這台電腦" });
    if (reply === "no") return "denied";
    if (reply === "lasting") this.trust(conversation_id, "commands");
    if (judged && first !== "judged") {
      this.change(id, { status: "reviewing", pending: null });
      await judged;
    }
    return isBlocked ? "blocked" : "done";
  }

  private async speak(id: string, line: Line, text: string, running: Running): Promise<void> {
    const reply = fill(text, this.turn(id).user_text);
    this.step(id, { kind: "first_token", reasoning: Boolean(line.reasoning) });
    this.change(id, { status: "streaming" });
    // Nobody reads the data of a component as it comes in, so it goes faster.
    const pieces = reply.match(/^\{.*$|[\s\S]{1,3}?(?=\n\{)|[\s\S]{1,3}/gmu)?.flatMap((piece) =>
      piece.length > 3 ? (piece.match(/.{1,24}/gu) ?? []) : piece,
    ) ?? [];
    for (const piece of pieces) {
      await rest(line.pace ?? 24);
      if (running.isStopped) return;
      const { conversation_id, reply_text } = this.turn(id);
      this.turns = this.turns.map((turn) => (turn.id === id ? { ...turn, reply_text: reply_text + piece } : turn));
      this.tell({ type: "turn.delta", data: { turn_id: id, conversation_id, offset: reply_text.length, text: piece } }, conversation_id);
    }
    this.running.delete(id);
    this.finish(id, line);
  }

  private finish(id: string, line: Line, at = Date.now()): void {
    const { reply_text, created_at } = this.turn(id);
    const reasoning = line.reasoning ?? "";
    const usage = { prompt_tokens: 1_240, output_tokens: Math.ceil(reply_text.length * 0.8) };
    if (line.fails) this.step(id, { kind: "failed", error: line.fails, response: null, reasoning }, at - created_at);
    else this.step(id, { kind: "completed", finish: "stop", usage, reply: reply_text, reasoning }, at - created_at);
    const state: TurnStatus = line.fails ? "failed" : "completed";
    this.change(id, { status: state, error: line.fails ?? null, usage: line.fails ? null : usage, finished_at: at });
  }

  private remember(text: string): void {
    const fact = text.replace(/^.*?記住/, "").trim() || text;
    const memory = { id: newId(), text: fact, created_at: Date.now() };
    this.kept = { ...this.kept, memories: [memory, ...this.kept.memories] };
  }

  /** A conversation from before the page was opened. */
  private recount(title: string, at: number, said: string[]): void {
    const conversation = { id: newId(), title, created_at: at, updated_at: at };
    this.conversations = [...this.conversations, conversation];
    said.forEach((text, position) => {
      const line = lineFor(text);
      const id = newId();
      const created_at = at + position * 60_000;
      const turn = { ...newTurn(id, conversation.id, text, position, 1), created_at, reply_text: fill(line.reply, text) };
      this.turns = [...this.turns, turn];
      this.step(id, { kind: "received", device: "這台電腦" }, 0);
      this.prepare(id, 40);
      this.step(id, { kind: "first_token", reasoning: false }, 460);
      this.finish(id, line, created_at + 2_900);
    });
  }
}

const TITLE_CHARS = 28;
function titleFrom(text: string): string {
  const line = [...text.split(/\s+/).join(" ")];
  return line.length > TITLE_CHARS ? `${line.slice(0, TITLE_CHARS).join("")}…` : line.join("");
}

const missing = (): ServerMessage => ({ type: "error", data: { code: "not_found", message: "not found" } });

const status = (): ServerMessage => ({
  type: "status",
  data: {
    status: {
      host_name: "這台電腦",
      version: "0.3.25-omni.1",
      model_slot: "openai_compatible",
      model: MODEL,
      model_state: "ready",
      context_tokens: 32_768,
      can_speak: false,
      can_hear: false,
      vram: { card: "NVIDIA GeForce RTX 5090", used_mb: 22_640, total_mb: 32_607 },
    },
  },
});

const newTurn = (id: string, conversation_id: string, user_text: string, position: number, attempt: number): TurnView => ({
  id,
  conversation_id,
  position,
  attempt,
  status: "queued",
  user_text,
  reply_text: "",
  device: "這台電腦",
  error: null,
  usage: null,
  pending: null,
  created_at: Date.now(),
  finished_at: null,
});
