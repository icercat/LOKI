// Stands in for the Tauri shell and the host's socket. Everything is passed to
// the page around this one, so all windows share a single pretend computer.
// Loaded as a classic script: it must run before any module asks for the shell.
(() => {
  const channel = "loki-demo";
  const waiting = new Map();
  const callbacks = new Map();
  const listeners = new Map();
  const sockets = new Map();
  let next = 1;
  const post = (message) => window.parent.postMessage({ channel, ...message }, "*");

  const on = (event, handler) => {
    const id = next++;
    listeners.set(id, { event, handler });
    return id;
  };

  window.isTauri = true;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: (_, id) => listeners.delete(id) };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
    transformCallback(callback) {
      const id = next++;
      callbacks.set(id, callback);
      return id;
    },
    unregisterCallback: (id) => callbacks.delete(id),
    invoke(command, args, options) {
      if (command === "plugin:event|listen") {
        return Promise.resolve(on(args.event, args.handler));
      }
      if (command === "plugin:event|unlisten") return Promise.resolve(listeners.delete(args.eventId));
      return new Promise((resolve, reject) => {
        const id = next++;
        waiting.set(id, { resolve, reject });
        post({ kind: "invoke", id, command, args, headers: options?.headers });
      });
    },
  };

  window.WebSocket = class {
    static CONNECTING = 0;
    static OPEN = 1;
    static CLOSING = 2;
    static CLOSED = 3;
    readyState = 0;
    constructor() {
      this.id = next++;
      sockets.set(this.id, this);
      post({ kind: "socket-open", id: this.id });
    }
    send(data) {
      post({ kind: "socket-send", id: this.id, data });
    }
    close() {
      this.readyState = 3;
      sockets.delete(this.id);
      post({ kind: "socket-close", id: this.id });
    }
  };

  window.addEventListener("message", ({ source, data }) => {
    if (source !== window.parent || data?.channel !== channel) return;
    if (data.kind === "result") {
      const { resolve, reject } = waiting.get(data.id) ?? {};
      waiting.delete(data.id);
      if (data.ok) resolve?.(data.value);
      else reject?.(data.value);
    } else if (data.kind === "theme") {
      if (data.theme) document.documentElement.dataset.theme = data.theme;
      else delete document.documentElement.dataset.theme;
    } else if (data.kind === "event") {
      for (const [id, { event, handler }] of listeners) {
        if (event === data.event) callbacks.get(handler)?.({ event, id, payload: data.payload });
      }
    } else if (data.kind === "socket-opened") {
      const socket = sockets.get(data.id);
      if (!socket) return;
      socket.readyState = 1;
      socket.onopen?.();
    } else if (data.kind === "socket-message") {
      sockets.get(data.id)?.onmessage?.({ data: data.data });
    }
  });
})();
