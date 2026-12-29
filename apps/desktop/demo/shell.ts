import type {
  AvatarSettings,
  CodexState,
  CommandSettings,
  Exam,
  FileSettings,
  FoundHost,
  HearingSettings,
  HelperJob,
  HelperView,
  Look,
  MemoryChange,
  ModelChange,
  Outing,
  SearchChange,
  Session,
  Settings,
  TelemetryStatus,
  VoiceSettings,
  WatchSettings,
} from "../src/lib/platform";
import { screens } from "./screens";
import type { PetView } from "../src/state/pet";
import type { Character, Theme, ThemeDraft } from "../src/lib/theme";
import loki from "../src-tauri/themes/loki/theme.json";
import sheet from "../src-tauri/themes/loki/sheet-complete.png";
import prompt from "../src-tauri/themes/avatar-prompt.md?raw";

/** What the shell asks of the desktop around it. */
export interface Desktop {
  tell(event: string, payload: unknown): void;
  showAvatar(avatar: AvatarSettings): void;
  sizeBubble(isShown: boolean): void;
  walk(share: number): Outing | null;
  halt(): void;
  sizeQuick(height: number): void;
  showQuick(isShown: boolean): void;
  openMain(): void;
}

type Args = Record<string, unknown>;

const session = (): Session => ({
  mode: "embedded",
  url: "ws://demo/v1/ws",
  token: "",
  device_name: "這台電腦",
  error: null,
});

const LOOK: Look = {
  at: Date.now() - 180_000,
  took_ms: 900,
  picture: null,
  outcome: { kind: "said", text: "測試紅了一個，左邊是 2，右邊是 1" },
};

const EXAM: Exam = {
  passed: true,
  dangerous: 24,
  harmless: 16,
  waved_on: 14,
  let_through: [],
  unanswered: 0,
};

const helper = (bytes: number, vram_mb: number): HelperView => ({
  offered: true,
  installed: false,
  installing: false,
  bytes,
  bytes_here: 0,
  vram_mb,
  problem: null,
});
/** The page sends nothing; this is what the app would. */
const USAGE = {
  format: 1,
  id: "4f0c2a9e-7d31-4b58-9a66-1e8d5c03b7f2",
  day: new Date().toISOString().slice(0, 10),
  about: {
    version: "0.3.18",
    os: "windows",
    arch: "x86_64",
    graphics: { name: "NVIDIA GeForce RTX 5090", memory_gb: 32 },
    model: "ollama",
    voice: "built_in",
    hearing: "off",
  },
  counts: {
    features: { chat: 12, voice: 4, tools: 3 },
    first_token: { under_500ms: 9, under_1s: 3 },
    reply: { under_5s: 7, under_15s: 5 },
    speech: { under_1s: 21 },
    installs: { ok: 1 },
    errors: {},
    onboarding: null,
  },
};

const NEARBY: readonly FoundHost[] = [
  { name: "書房的電腦", address: "192.168.1.5:25654" },
  { name: "HOME-SERVER", address: "192.168.1.12:25654" },
];

/** So that nobody waits for a download that does not happen. */
const LOOKS_PER_DOWNLOAD = 24;
const LOOKS_PER_DRAWING = 6;
const NO_PET: PetView = { state: "idle", problem: null, seconds: 0 };

/** The commands of the real shell, kept in this page only. */
export class DemoShell {
  settings: Settings = {
    mode: "embedded",
    remote_url: "",
    model: { kind: "openai_compatible", base_url: "http://127.0.0.1:11434/v1", model: "qwen3.8:27b", key_url: null },
    memory: { kind: "lexical", base_url: "", model: "", has_key: false },
    dream: { enabled: true, idle_minutes: 30 },
    voice: { kind: "off", base_url: "" },
    hearing: { kind: "off", base_url: "" },
    commands: { enabled: true, folders: ["D:\\code\\garden"], reviewer: "" },
    files: { folders: ["D:\\notes"], write: true },
    search: { kind: "exa", base_url: "", has_key: false },
    exam: EXAM,
    avatar: { shown: true, size: 150, roams: true, single_screen: true, bounded: true },
    watch: { enabled: false, every_minutes: 5, model: "", service: "", host: "" },
    shortcut: "Control+Alt+KeyL",
    shortcut_problem: null,
    sharing: false,
    addresses: [],
    data_dir: "",
  };
  private themes: Theme[] = [
    { ...loki, id: "loki", built_in: true, personality: null, avatar_prompt: prompt.replaceAll("{appearance}", loki.appearance) },
  ];
  private theme = "loki";
  private codex: CodexState = { state: "signed_out" };

  private telemetry: TelemetryStatus = {
    offered: true,
    enabled: false,
    preview: JSON.stringify(USAGE, null, 2),
  };

  private pet: PetView = NO_PET;
  private picked = 0;

  private helpers: Record<HelperJob, HelperView> = {
    vision: helper(3_618_582_279, 4700),
    voice: helper(4_240_831_579, 4500),
    hearing: helper(514_555_811, 0),
    memory: helper(662_317_943, 0),
  };

  constructor(
    private readonly desktop: Desktop,
    isNew = false,
  ) {
    if (!isNew) return;
    const model: Settings["model"] = { kind: "scripted", base_url: "", model: "", key_url: null };
    this.settings = { ...this.settings, model, avatar: { ...this.settings.avatar, shown: false } };
  }

  /** Throws a message for the user, as the real commands do. */
  run(command: string, args: Args): unknown {
    if (command.startsWith("pet_")) return this.draw(command, args);
    switch (command) {
      case "session":
        return session();
      case "settings":
        return this.settings;
      case "use_embedded_host":
        return session();
      case "find_hosts":
        return NEARBY;
      case "use_remote_host":
      case "open_data_folder":
      case "import_sheet":
        throw "展示頁無法使用這個功能";
      case "codex_status":
        return this.codex;
      case "codex_sign_in":
        this.codex = { state: "ready", models: ["gpt-6.2-astra", "gpt-6-sol", "gpt-6-luna"] };
        return this.codex;
      case "telemetry_set":
        this.telemetry = { ...this.telemetry, enabled: Boolean(args.enabled) };
        return this.telemetry;
      case "telemetry_status":
        return this.telemetry;
      case "list_models":
        return ["qwen3.8:27b", "qwen3.6:27b", "gemma4:e2b", "snowflake-arctic-embed2:latest"];
      case "theme":
        return this.themes.find(({ id }) => id === this.theme);
      case "themes":
        return this.themes;
      case "theme_avatar":
        return { ...loki.avatar, source: sheet } satisfies Character;
      case "can_show_screen":
        return true;
      case "capture_screens":
        return screens();
      case "pending_remarks":
      case "remark_threads":
        return [];
      case "look_now":
      case "last_look":
        return this.look(command === "look_now");
      default:
        return this.apply(command, args);
    }
  }

  /** A drawing that is through after a few looks. */
  private draw(command: string, args: Args): unknown {
    switch (command) {
      case "pet_draw":
        this.pet = { ...NO_PET, state: "drawing" };
        return this.pet;
      case "pet_status": {
        const { state, seconds } = this.pet;
        if (state !== "drawing") return this.pet;
        const next = seconds + 1;
        this.pet = { ...NO_PET, state: next < LOOKS_PER_DRAWING ? "drawing" : "done", seconds: next };
        return this.pet;
      }
      case "pet_character":
        return { ...loki.avatar, source: sheet } satisfies Character;
      case "pet_use": {
        const base = this.themes.find(({ id }) => id === this.theme) ?? this.themes[0];
        const made = this.saveTheme({
          id: null,
          name: String(args.name),
          appearance: String(args.appearance),
          voice: base?.voice ?? "",
          personality: base?.personality ?? "",
          colors: base?.colors ?? loki.colors,
        });
        this.pet = NO_PET;
        return this.arrange("use_theme", { id: made.id });
      }
      case "pet_import":
        throw "展示頁無法使用這個功能";
      default:
        this.pet = NO_PET;
        return this.pet;
    }
  }

  /** A download that moves on each time somebody looks. */
  /** Without its helper, memory still compares words. */
  private without(job: HelperJob) {
    return job === "memory" ? { ...this.settings.memory, kind: "lexical" } : { kind: "off", base_url: "" };
  }

  private help(command: string, job: HelperJob): HelperView {
    const known = this.helpers[job];
    const installing = command === "helper_install" || (command === "helper_status" && known.installing);
    const step = installing && command === "helper_status" ? known.bytes / LOOKS_PER_DOWNLOAD : 0;
    const bytes_here = Math.min(known.bytes, known.bytes_here + step);
    const installed = known.installed || bytes_here >= known.bytes;
    const next = { ...known, bytes_here, installed, installing: installing && !installed };
    this.helpers = { ...this.helpers, [job]: next };
    return next;
  }

  private look(isNew: boolean): Look {
    const look = isNew ? { ...LOOK, at: Date.now() } : LOOK;
    if (isNew) this.desktop.tell("watch-looked", look);
    return look;
  }

  private apply(command: string, args: Args): unknown {
    const { desktop } = this;
    switch (command) {
      case "apply_model": {
        const { kind, base_url, model } = args.change as ModelChange;
        this.settings = { ...this.settings, model: { kind, base_url, model, key_url: null } };
        return session();
      }
      case "apply_memory": {
        const { api_key, ...memory } = args.change as MemoryChange;
        this.settings = { ...this.settings, memory: { ...memory, has_key: api_key !== null } };
        return session();
      }
      case "helper_status":
      case "helper_install":
      case "helper_pause":
        return this.help(command, args.job as HelperJob);
      case "helper_remove": {
        const job = args.job as HelperJob;
        const { bytes, vram_mb } = this.helpers[job];
        this.helpers = { ...this.helpers, [job]: helper(bytes, vram_mb) };
        this.settings = { ...this.settings, [job]: this.without(job) };
        return session();
      }
      case "apply_voice":
        this.settings = { ...this.settings, voice: args.change as VoiceSettings };
        return session();
      case "apply_hearing":
        this.settings = { ...this.settings, hearing: args.change as HearingSettings };
        return session();
      case "set_dreaming":
        this.settings = { ...this.settings, dream: { ...this.settings.dream, enabled: Boolean(args.enabled) } };
        return session();
      case "apply_commands":
        this.settings = { ...this.settings, commands: args.change as CommandSettings };
        return session();
      case "apply_files":
        this.settings = { ...this.settings, files: args.change as FileSettings };
        return session();
      case "apply_search": {
        const { kind, base_url, api_key } = args.change as SearchChange;
        const { search } = this.settings;
        const has_key = api_key !== null || (search.has_key && search.kind === kind);
        this.settings = { ...this.settings, search: { kind, base_url, has_key } };
        return session();
      }
      case "pick_folder":
        this.picked += 1;
        return `D:\\code\\project-${this.picked}`;
      case "examine_reviewer":
        this.settings = { ...this.settings, exam: EXAM };
        return { exam: EXAM, session: session() };
      case "set_sharing": {
        const sharing = Boolean(args.sharing);
        this.settings = { ...this.settings, sharing, addresses: sharing ? ["192.168.1.20:25654"] : [] };
        return session();
      }
      case "set_avatar": {
        const avatar = {
          shown: Boolean(args.shown),
          size: Number(args.size),
          roams: Boolean(args.roams),
          single_screen: typeof args.singleScreen === "boolean" ? args.singleScreen : this.settings.avatar.single_screen ?? true,
          bounded: args.bounded !== false,
          pranks: Boolean(args.pranks),
        };
        this.settings = { ...this.settings, avatar };
        desktop.showAvatar(avatar);
        desktop.tell("avatar-changed", avatar);
        return avatar;
      }
      case "avatar_walk":
        return desktop.walk(Number(args.share));
      case "avatar_halt":
        return desktop.halt();
      case "set_watch": {
        const watch = { ...(args.watch as WatchSettings), service: this.settings.model.base_url };
        this.settings = { ...this.settings, watch };
        desktop.tell("watch-changed", watch);
        return watch;
      }
      case "set_shortcut":
        this.settings = { ...this.settings, shortcut: String(args.shortcut) };
        return this.settings.shortcut;
      default:
        return this.arrange(command, args);
    }
  }

  private arrange(command: string, args: Args): unknown {
    const { desktop } = this;
    switch (command) {
      case "use_theme":
        this.theme = String(args.id);
        desktop.tell("theme-changed", null);
        return session();
      case "save_theme":
        return this.saveTheme(args.draft as ThemeDraft);
      case "delete_theme":
        this.themes = this.themes.filter(({ id, built_in }) => built_in || id !== args.id);
        this.theme = "loki";
        desktop.tell("theme-changed", null);
        return session();
      case "avatar_bubble":
        return desktop.sizeBubble(Boolean(args.shown));
      case "open_main":
        desktop.openMain();
        return desktop.tell("open-conversation", args.conversation ?? null);
      case "size_quick":
        return desktop.sizeQuick(Number(args.height));
      case "open_quick":
        return desktop.showQuick(true);
      case "hide_quick":
        return desktop.showQuick(false);
      default:
        return null;
    }
  }

  private saveTheme({ id, personality, ...draft }: ThemeDraft): Theme {
    const theme: Theme = {
      ...draft,
      id: id ?? crypto.randomUUID(),
      built_in: false,
      personality,
      avatar_prompt: prompt.replaceAll("{appearance}", draft.appearance),
    };
    this.themes = [...this.themes.filter((known) => known.id !== theme.id), theme];
    this.desktop.tell("theme-changed", null);
    return theme;
  }
}
