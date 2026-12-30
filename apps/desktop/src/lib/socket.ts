import type { ClientMessage } from "../protocol/ClientMessage";
import type { ServerEnvelope } from "../protocol/ServerEnvelope";
import type { ServerMessage } from "../protocol/ServerMessage";

const PROTOCOL_VERSION = 1;
const RETRY_MS = [400, 1_000, 2_000, 4_000, 8_000];
const REQUEST_TIMEOUT_MS = 15_000;
// The authenticated omni.start envelope alone has room for both base64 parts.
const MAX_OMNI_MESSAGE_BYTES = 6 * 1024 * 1024;

export type LinkState = "connecting" | "online" | "offline" | "refused";
export type Welcome = Extract<ServerMessage, { type: "welcome" }>["data"];

export interface Endpoint {
  url: string;
  token: string;
}

export interface LinkHandlers {
  onState(state: LinkState, detail?: string): void;
  onWelcome(welcome: Welcome): void;
  onMessage(message: ServerMessage): void;
}

export class RequestError extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(message);
  }
}

interface Waiting {
  resolve(message: ServerMessage): void;
  reject(error: RequestError): void;
  timer: ReturnType<typeof setTimeout>;
}

/** One connection to a host. Reconnects by itself until closed or refused. */
export class HostLink {
  private socket: WebSocket | null = null;
  private waiting = new Map<string, Waiting>();
  private retry: ReturnType<typeof setTimeout> | null = null;
  private attempts = 0;
  private closed = false;

  constructor(
    private readonly endpoint: Endpoint,
    private readonly deviceName: string,
    private readonly handlers: LinkHandlers,
  ) {
    this.open();
  }

  /** Resolves with the host's direct answer; rejects with its error. */
  request(message: ClientMessage, timeoutMs = REQUEST_TIMEOUT_MS): Promise<ServerMessage> {
    return new Promise((resolve, reject) => {
      const socket = this.socket;
      if (socket?.readyState !== WebSocket.OPEN) {
        reject(new RequestError("offline", "not connected"));
        return;
      }
      const id = crypto.randomUUID();
      const payload = JSON.stringify({ v: PROTOCOL_VERSION, request_id: id, ...message });
      if (message.type === "omni.start" && new TextEncoder().encode(payload).byteLength > MAX_OMNI_MESSAGE_BYTES) {
        reject(new RequestError("omni_too_large", ""));
        return;
      }
      const timer = setTimeout(() => {
        this.waiting.delete(id);
        reject(new RequestError("timeout", "the host did not answer"));
      }, timeoutMs);
      this.waiting.set(id, { resolve, reject, timer });
      socket.send(payload);
    });
  }

  close(): void {
    this.closed = true;
    if (this.retry) clearTimeout(this.retry);
    this.dropWaiting();
    this.socket?.close();
  }

  private open(): void {
    this.handlers.onState("connecting");
    let socket: WebSocket;
    try {
      socket = new WebSocket(this.endpoint.url);
    } catch {
      this.handlers.onState("refused", "bad_address");
      return;
    }
    this.socket = socket;
    let refused: string | null = null;
    let greeted = false;

    socket.onopen = () => {
      this.request({
        type: "hello",
        data: { token: this.endpoint.token, device_name: this.deviceName },
      }).catch(() => undefined);
    };
    socket.onmessage = (event: MessageEvent<string>) => {
      const envelope = JSON.parse(event.data) as ServerEnvelope;
      if (envelope.type === "welcome") {
        greeted = true;
        this.attempts = 0;
        this.handlers.onState("online");
        this.handlers.onWelcome(envelope.data);
      } else if (!greeted && envelope.type === "error") {
        refused = envelope.data.code;
      }
      this.settle(envelope);
      this.handlers.onMessage(envelope);
    };
    socket.onclose = () => {
      this.dropWaiting();
      if (this.closed) return;
      if (refused) {
        this.handlers.onState("refused", refused);
        return;
      }
      this.handlers.onState("offline");
      // Whoever heard that may have given up on this link.
      if (this.closed) return;
      const delay = RETRY_MS[Math.min(this.attempts, RETRY_MS.length - 1)];
      this.attempts += 1;
      this.retry = setTimeout(() => this.open(), delay);
    };
  }

  private settle(envelope: ServerEnvelope): void {
    const waiting = envelope.request_id && this.waiting.get(envelope.request_id);
    if (!waiting || !envelope.request_id) return;
    this.waiting.delete(envelope.request_id);
    clearTimeout(waiting.timer);
    if (envelope.type === "error") {
      waiting.reject(new RequestError(envelope.data.code, envelope.data.message));
    } else {
      waiting.resolve(envelope);
    }
  }

  private dropWaiting(): void {
    for (const { reject, timer } of this.waiting.values()) {
      clearTimeout(timer);
      reject(new RequestError("offline", "the connection closed"));
    }
    this.waiting.clear();
  }
}
