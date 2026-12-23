import type { ClientEnvelope } from "../src/protocol/ClientEnvelope";
import type { Conversation } from "../src/protocol/Conversation";
import type { Device } from "../src/protocol/Device";
import type { Memory } from "../src/protocol/Memory";
import type { ServerMessage } from "../src/protocol/ServerMessage";
import type { StepDetail } from "../src/protocol/StepDetail";
import type { TraceStep } from "../src/protocol/TraceStep";
import type { TurnStatus } from "../src/protocol/TurnStatus";
import type { TurnView } from "../src/protocol/TurnView";
import { fill, type Line, lineFor, MEMORIES, PAST } from "./script";

const HOUR = 3_600_000;
const FIRST_WORD_MS = 420;
const MODEL = "qwen3.8:27b";
const newId = () => crypto.randomUUID();
const rest = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

export interface Peer {
  send(data: string): void;
  opened: string | null;
  isAvatar: boolean;
}

interface Running {
  isStopped: boolean;
  answer: ((allow: boolean) => void) | null;
}

/** Answers from a script, but speaks the host's protocol like the real one. */
export class DemoHost {
  readonly peers = new Set<Peer>();
  private conversations: Conversation[] = [];
  private turns: TurnView[] = [];
  private readonly traces = new Map<string, TraceStep[]>();
  private readonly running = new Map<string, Running>();
  private memories: Memory[];
  private devices: Device[] = [];

  constructor() {
    this.memories = MEMORIES.map((text, index) => ({
      id: newId(),
      text,
      created_at: Date.now() - (index * 40 + 1) * HOUR,
    }));
    for (const past of PAST) this.recount(past.title, Date.now() - past.ago * HOUR, past.said);
  }

  receive(peer: Peer, data: string): void {
    const { request_id, ...message } = JSON.parse(data) as ClientEnvelope;
    const answer = this.handle(peer, message as ClientEnvelope);
    peer.send(JSON.stringify({ v: 1, request_id, ...answer }));
  }

  private handle(peer: Peer, message: ClientEnvelope): ServerMessage {
    switch (message.type) {
      case "hello":
        return { type: "welcome", data: { host_name: "這台電腦", device_name: "這台電腦", owner: true } };
      case "conversation.list":
        return { type: "conversation.list", data: { items: this.conversations } };
      case "conversation.open": {
        const conversation = this.conversations.find(({ id }) => id === message.data.id);
        if (!conversation) return missing();
        peer.opened = conversation.id;
        return { type: "conversation.snapshot", data: { conversation, turns: this.turnsOf(conversation.id) } };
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
      case "turn.approve":
        this.running.get(message.data.turn_id)?.answer?.(message.data.allow);
        return { type: "ok" };
      case "turn.trace": {
        const { turn_id } = message.data;
        return { type: "turn.trace", data: { turn_id, steps: this.traces.get(turn_id) ?? [] } };
      }
      case "memory.list": {
        const data = { items: this.memories, exchanges: this.turns.length, source: "lexical" };
        return { type: "memory.list", data };
      }
      case "memory.remove":
        this.memories = this.memories.filter(({ id }) => id !== message.data.id);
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
      default:
        return { type: "error", data: { code: "unavailable", message: "not in the demo" } };
    }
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
    const next = { ...conversation, title: conversation.title || text.slice(0, 40), updated_at: Date.now() };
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
    this.running.set(turn.id, { isStopped: false, answer: null });
    void this.play(turn.id);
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
    running.answer?.(false);
    this.running.delete(id);
    this.step(id, { kind: "cancelled", stage: "stream", reasoning: "" });
    this.change(id, { status: "cancelled", pending: null, finished_at: Date.now() });
  }

  private async play(id: string): Promise<void> {
    const running = this.running.get(id) as Running;
    const line = lineFor(this.turn(id).user_text);
    await rest(30);
    if (running.isStopped) return;
    this.step(id, { kind: "received", device: "這台電腦" });
    this.prepare(id);
    this.change(id, { status: "calling_model" });
    await rest(FIRST_WORD_MS);
    if (running.isStopped) return;
    const isAllowed = await this.useTool(id, line, running);
    if (running.isStopped) return;
    if (line.remembers && isAllowed) this.remember(this.turn(id).user_text);
    await this.speak(id, line, isAllowed ? line.reply : (line.denied ?? line.reply), running);
  }

  private prepare(id: string, at?: number): void {
    const { user_text } = this.turn(id);
    const items = this.memories.slice(0, 2).map(({ text, created_at }) => ({ text, score: 0.62, created_at }));
    if (items.length) this.step(id, { kind: "memory_recalled", source: "lexical", items, error: null }, at);
    this.step(id, { kind: "context_built", included: 2, omitted: 0, estimated_tokens: 1_240, budget_tokens: 30_720 }, at);
    const body = { model: MODEL, messages: [{ role: "system", content: "You are Loki." }, { role: "user", content: user_text }] };
    this.step(id, { kind: "model_called", slot: "openai_compatible", model: MODEL, endpoint: "http://127.0.0.1:11434/v1/chat/completions", body }, at);
  }

  private async useTool(id: string, line: Line, running: Running): Promise<boolean> {
    const { tool } = line;
    if (!tool) return true;
    const message = this.turn(id).user_text;
    const values = Object.entries(tool.arguments).map(([key, value]) => [key, fill(value, message)]);
    const call = { call_id: newId(), name: tool.name, arguments: Object.fromEntries(values) as Record<string, string> };
    this.step(id, { kind: "tool_requested", call, needs_approval: tool.asks });
    let isAllowed = true;
    if (tool.asks) {
      const answered = new Promise<boolean>((resolve) => {
        running.answer = resolve;
      });
      this.change(id, { status: "awaiting_approval", pending: call });
      isAllowed = await answered;
      running.answer = null;
      if (running.isStopped) return false;
    }
    this.change(id, { status: "running_tool", pending: null });
    await rest(isAllowed ? 500 : 60);
    if (running.isStopped) return false;
    const output = isAllowed ? fill(tool.output, message) : "the user did not allow this";
    this.step(id, { kind: "tool_finished", call_id: call.call_id, outcome: isAllowed ? "done" : "denied", output });
    return isAllowed;
  }

  private async speak(id: string, line: Line, text: string, running: Running): Promise<void> {
    const reply = fill(text, this.turn(id).user_text);
    this.step(id, { kind: "first_token", reasoning: Boolean(line.reasoning) });
    this.change(id, { status: "streaming" });
    const pieces = reply.match(/[\s\S]{1,3}/gu) ?? [];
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
    this.memories = [{ id: newId(), text: fact, created_at: Date.now() }, ...this.memories];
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

const missing = (): ServerMessage => ({ type: "error", data: { code: "not_found", message: "not found" } });

const status = (): ServerMessage => ({
  type: "status",
  data: {
    status: {
      host_name: "這台電腦",
      version: "0.3.0",
      model_slot: "openai_compatible",
      model: MODEL,
      model_state: "ready",
      context_tokens: 32_768,
      can_speak: false,
      can_hear: false,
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
