import type { AvatarSettings, Outing } from "../src/lib/platform";
import { DemoHost, type Peer } from "./host";
import { type Desktop, DemoShell } from "./shell";

const CHANNEL = "loki-demo";
const BUBBLE = { width: 260, height: 132 };

const find = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const quick = find<HTMLIFrameElement>("quick");
const avatar = find<HTMLIFrameElement>("avatar");
const frames = [find<HTMLIFrameElement>("app"), avatar, quick];

// For looking at one window by itself: ?view=app|avatar|quick&theme=dark
const query = new URLSearchParams(location.search);
find("desktop").dataset.view = query.get("view") ?? "";
const theme = query.get("theme");
if (theme) document.documentElement.dataset.theme = theme;

// ?welcome=1 is the app as somebody new finds it.
const isNew = query.get("welcome") === "1";
if (isNew) localStorage.removeItem("loki.welcomed");

const host = new DemoHost(isNew);
const peers = new Map<string, Peer>();
let hasBubble = false;
let size = 150;
/** The middle of the character, from the left. */
let spot = 0;
let walking: Animation | null = null;
const EDGE = BUBBLE.width / 2;

function placeAvatar(): void {
  avatar.style.width = `${Math.max(size, hasBubble ? BUBBLE.width : 0)}px`;
  avatar.style.height = `${size + (hasBubble ? BUBBLE.height : 0)}px`;
  const room = find("desktop").clientWidth;
  spot = Math.max(EDGE, Math.min(room - EDGE, spot || room - EDGE - 24));
  avatar.style.left = `${spot}px`;
}

/** Stays where the walk has brought it. */
function halt(): void {
  if (!walking) return;
  const { left, width } = avatar.getBoundingClientRect();
  walking.cancel();
  walking = null;
  spot = left - find("desktop").getBoundingClientRect().left + width / 2;
  placeAvatar();
}

/** Like the shell's own, only that it never falls. */
function walk(share: number): Outing | null {
  halt();
  const room = share < 0 ? spot - EDGE : find("desktop").clientWidth - EDGE - spot;
  const distance = Math.max(0, room) * share;
  if (Math.abs(distance) < 40) return null;
  const ms = (Math.abs(distance) / (size * 0.55) / 0.85) * 1_000;
  const from = spot;
  spot += distance;
  placeAvatar();
  walking = avatar.animate([{ left: `${from}px` }, { left: `${spot}px` }], {
    duration: ms,
    easing: "cubic-bezier(0.2, 0.1, 0.8, 0.9)",
  });
  return { gait: "walk", direction: Math.sign(distance), ms };
}
window.addEventListener("resize", () => {
  halt();
  placeAvatar();
});

const tell = (event: string, payload: unknown) => {
  for (const { contentWindow } of frames) {
    contentWindow?.postMessage({ channel: CHANNEL, kind: "event", event, payload }, "*");
  }
};

function showQuick(isShown: boolean): void {
  quick.hidden = !isShown;
  if (!isShown) return;
  quick.focus();
  tell("quick-shown", null);
}

const desktop: Desktop = {
  tell,
  showAvatar(next: AvatarSettings) {
    size = next.size;
    avatar.hidden = !next.shown;
    placeAvatar();
  },
  walk,
  halt,
  sizeBubble(isShown) {
    halt();
    hasBubble = isShown;
    placeAvatar();
  },
  sizeQuick(height) {
    quick.style.height = `${Math.min(560, Math.max(64, height))}px`;
  },
  showQuick,
  openMain: () => showQuick(false),
};
const shell = new DemoShell(desktop, isNew);

interface FromFrame {
  channel: string;
  kind: string;
  id: number;
  command: string;
  args?: Record<string, unknown>;
  data: string;
}

window.addEventListener("message", ({ source, data }: MessageEvent<FromFrame | null>) => {
  const index = frames.findIndex(({ contentWindow }) => contentWindow === source);
  if (index < 0 || data?.channel !== CHANNEL) return;
  const reply = (message: object) => (source as Window).postMessage({ channel: CHANNEL, id: data.id, ...message }, "*");
  const key = `${index}/${data.id}`;
  if (data.kind === "shortcut") {
    toggle();
  } else if (data.kind === "invoke") {
    try {
      reply({ kind: "result", ok: true, value: shell.run(data.command, data.args ?? {}) });
    } catch (problem) {
      reply({ kind: "result", ok: false, value: String(problem) });
    }
  } else if (data.kind === "socket-open") {
    const peer: Peer = { opened: null, isAvatar: false, send: (text) => reply({ kind: "socket-message", data: text }) };
    peers.set(key, peer);
    host.peers.add(peer);
    reply({ kind: "socket-opened" });
  } else if (data.kind === "socket-send") {
    const peer = peers.get(key);
    if (peer) host.receive(peer, data.data);
  } else if (data.kind === "socket-close") {
    const peer = peers.get(key);
    if (peer) host.peers.delete(peer);
    peers.delete(key);
  }
});

/** The page around may choose light or dark; the windows follow. */
function dress(): void {
  const chosen = document.documentElement.dataset.theme ?? null;
  for (const { contentWindow } of frames) {
    contentWindow?.postMessage({ channel: CHANNEL, kind: "theme", theme: chosen }, "*");
  }
}
new MutationObserver(dress).observe(document.documentElement, { attributeFilter: ["data-theme"] });

const toggle = () => showQuick(quick.hidden === true);
find("ask").addEventListener("click", toggle);
const onKey = (event: KeyboardEvent) => {
  if (!event.ctrlKey || !event.altKey || event.code !== "KeyL") return;
  event.preventDefault();
  toggle();
};
window.addEventListener("keydown", onKey);
find("list").addEventListener("click", () => {
  frames[0]?.contentWindow?.postMessage({ channel: CHANNEL, kind: "list" }, "*");
});
// Opened only now: a window that starts earlier would talk to nobody.
for (const frame of frames) {
  frame.addEventListener("load", dress);
  frame.src = frame.dataset.page ?? "";
}
quick.style.height = "64px";
placeAvatar();
if (query.get("view") === "quick") showQuick(true);
