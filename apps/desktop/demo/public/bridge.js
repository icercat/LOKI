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

  // Loki is made for Windows first, so that is the computer it pretends to be.
  Object.defineProperty(navigator, "platform", { value: "Win32" });
  Object.defineProperty(navigator, "userAgent", {
    value: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0",
  });

  // A page shown inside another may be refused storage: remember until it closes.
  try {
    window.localStorage.getItem("");
  } catch {
    const kept = new Map();
    const storage = {
      getItem: (key) => kept.get(key) ?? null,
      setItem: (key, value) => void kept.set(key, String(value)),
      removeItem: (key) => void kept.delete(key),
    };
    Object.defineProperty(window, "localStorage", { value: storage });
  }

  // The page around cannot always hear keys pressed in here.
  window.addEventListener("keydown", (event) => {
    if (!event.ctrlKey || !event.altKey || event.code !== "KeyL") return;
    event.preventDefault();
    post({ kind: "shortcut" });
  });

  // The app needs a computer's width. On a phone its list slides over instead.
  const narrow = document.createElement("style");
  narrow.textContent = `@media (max-width: 640px) {
    html .app, html .app.has-sheet { grid-template-columns: minmax(0, 1fr); }
    html .sidebar { display: none; }
    html .thread { margin: 0; border-radius: 0; }
    html.show-list .sidebar { display: flex; position: fixed; inset: 0; z-index: 9; background: var(--canvas); }
  }`;
  document.head.append(narrow);
  const root = document.documentElement;
  root.addEventListener("click", ({ target }) => {
    if (target.closest?.(".conversation-open, .compose, .sidebar .icon-button")) root.classList.remove("show-list");
  });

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
    } else if (data.kind === "list") {
      root.classList.toggle("show-list");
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
