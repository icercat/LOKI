import { CompressionSection } from "./CompressionSection";
import { HostForms, serverCall, serverForms, type ServerValues } from "./HostForms";
import { request } from "../../state/store";
import { useEffect, useMemo, useRef, useState } from "react";
import { version as clientVersion } from "../../../package.json";
import {
  isDesktop,
  loadSettings,
  onAvatarChanged,
  onWatchChanged,
  openDataFolder,
  setAvatar,
  type AvatarSettings,
  type Session,
  type Settings as Values,
} from "../../lib/platform";
import { connect, openSettings, useLoki } from "../../state/store";
import { isUpdateDesktop } from "../../state/updateActivity";
import { openWelcome } from "../../state/welcome";
import { Dialog } from "../../ui/Dialog";
import { Icon, type IconName } from "../../ui/Icon";
import { CommandSection } from "./CommandSection";
import { AudienceSection } from "./AudienceSection";
import { DeviceSection } from "./DeviceSection";
import { DebugConsole } from "./DebugConsole";
import { FileSection } from "./FileSection";
import { HearingSection } from "./HearingSection";
import { DeviceAudio } from "./DeviceAudio";
import { ServerConsole } from "./ServerConsole";
import { ServerGrant } from "./ServerGrant";
import { HostSection } from "./HostSection";
import { MemorySection } from "./MemorySection";
import { ModelSection } from "./ModelSection";
import { PrivacyControl } from "./PrivacyControl";
import { QuickSection } from "./QuickSection";
import { StartupSection } from "./StartupSection";
import { StressSection } from "./StressSection";
import { VramBudgetSection } from "./VramBudgetSection";
import { RemoteSettings } from "./RemoteSettings";
import { SearchSection } from "./SearchSection";
import { ThemeSection } from "./ThemeSection";
import { ToolsSection } from "./ToolsSection";
import { UpdateCountdown, UpdateSection } from "./UpdateSection";
import { VoiceSection } from "./VoiceSection";
import { ReadingLanguage, VoiceSamples } from "./ReadingLanguage";
import { WatchSection } from "./WatchSection";

type Page =
  | "model"
  | "theme"
  | "memory"
  | "voice"
  | "search"
  | "files"
  | "commands"
  | "tools"
  | "watch"
  | "audience"
  | "startup"
  | "update"
  | "quick"
  | "remote"
  | "debug"
  | "host";

/** Embedded controls use desktop commands. Remote settings use the active socket. */
const PAGES: readonly { id: Page; name: string; icon: IconName; needsOwnHost?: boolean }[] = [
  { id: "model", name: "模型", icon: "model", needsOwnHost: true },
  { id: "theme", name: "主題", icon: "theme" },
  { id: "memory", name: "記憶與知識", icon: "memory", needsOwnHost: true },
  { id: "voice", name: "語音", icon: "voice", needsOwnHost: true },
  { id: "search", name: "搜尋", icon: "search", needsOwnHost: true },
  { id: "files", name: "檔案", icon: "file", needsOwnHost: true },
  { id: "commands", name: "執行指令", icon: "terminal", needsOwnHost: true },
  { id: "tools", name: "工具 Tools", icon: "tool" },
  { id: "watch", name: "看螢幕", icon: "eye", needsOwnHost: true },
  { id: "audience", name: "直播聊天室", icon: "shield" },
  { id: "startup", name: "開機啟動", icon: "devices" },
  { id: "update", name: "更新", icon: "retry" },
  { id: "quick", name: "快速對話", icon: "keys" },
  { id: "remote", name: "進階設定", icon: "devices" },
  { id: "debug", name: "除錯主控台", icon: "terminal" },
  { id: "host", name: "主機與裝置", icon: "devices" },
];

export function Settings() {
  const [loaded, setLoaded] = useState<Values | null>(null);
  const [chosen, setChosen] = useState<Page | null>(null);
  const [liveAvatar, setLiveAvatar] = useState<AvatarSettings | null>(null);
  const avatarRevision = useRef(0);
  const values = useMemo(() => loaded && liveAvatar ? { ...loaded, avatar: liveAvatar } : loaded, [loaded, liveAvatar]);

  const reload = () => {
    if (!isDesktop) return;
    const before = avatarRevision.current;
    void loadSettings().then(next => {
      setLoaded(next);
      if (avatarRevision.current === before) setLiveAvatar(null);
    });
  };
  // Every change of the host comes with a new session.
  const session = useLoki((state) => state.session);
  useEffect(reload, [session]);
  // The pet menu can change the avatar while another tab is open.
  useEffect(() => {
    if (!isDesktop) return;
    let active = true;
    let unsubscribe: (() => void) | undefined;
    const follow = async () => {
      const stop = await onAvatarChanged(avatar => {
        if (!active) return;
        avatarRevision.current++;
        setLiveAvatar(avatar);
      });
      if (active) unsubscribe = stop;
      else stop();
    };
    // Direct saves still return the current preferences without events.
    void follow().catch(() => undefined);
    return () => {
      active = false;
      unsubscribe?.();
    };
  }, []);
  const saveAvatar = async (next: AvatarSettings) => {
    const before = ++avatarRevision.current;
    const saved = await setAvatar(next);
    // A later menu event or slider edit takes precedence over this response.
    if (avatarRevision.current === before) {
      avatarRevision.current++;
      setLiveAvatar(saved);
    }
  };
  // Retain the actual saved switch across tabs, including pet menu changes.
  useEffect(() => {
    if (!isDesktop) return;
    const following = onWatchChanged(watch => setLoaded(current => current && { ...current, watch }));
    return () => void following.then(stop => stop());
  }, []);
  const adopt = (session: Session) => connect(session);

  const isOwnHost = session?.mode !== "remote" && values?.mode === "embedded";
  const canConfigure = useLoki((state) => state.welcome?.can_configure === true);
  const welcome = useLoki((state) => state.welcome);
  const remote = session?.mode === "remote";
  const admin = remote && canConfigure && !!session;
  const [snapshot, setSnapshot] = useState<{ session: Session; values: ServerValues } | null>(null);
  const [problem, setProblem] = useState("");
  const [restart, setRestart] = useState(false);
  const [revision, setRevision] = useState(0);
  useEffect(() => {
    let active = true;
    setSnapshot(null);
    setProblem("");
    setRestart(false);
    if (admin) {
      void serverCall<ServerValues>("read").then((next) => {
        if (active) setSnapshot({ session, values: next });
      }).catch(() => {
        if (active) setProblem("讀取失敗，請確認伺服器版本為 0.3.2 或更新版本");
      });
    }
    return () => { active = false; };
  }, [admin, session, welcome, revision]);
  const saved = admin && snapshot?.session === session ? snapshot.values : null;
  const context = useMemo(() => saved && session ? {
    saved,
    deviceId: welcome?.device_id,
    endpoint: session.url,
    installed(job: Exclude<import("../../lib/platform").HelperJob, "voice" | "vision">, ready: boolean) {
      setSnapshot({ session, values: { ...saved, helpers: { ...saved.helpers, [job]: ready } } });
    },
    actions: serverForms(session, saved, (next, needsRestart) => {
      setSnapshot({ session, values: next });
      if (needsRestart) setRestart(true);
    }),
  } : null, [saved, session, welcome?.device_id]);

  const pages = PAGES.filter(({ id, needsOwnHost }) => {
    if (id === "debug") return isDesktop;
    if (id === "voice") return true;
    if (id === "tools") return isDesktop;
    if (id === "audience") return isDesktop;
    if (id === "remote") return isDesktop || admin;
    if (id === "startup") return isDesktop && /Win/i.test(navigator.platform || navigator.userAgent);
    if (id === "update") return isUpdateDesktop();
    if (id === "watch") return isOwnHost || admin || (isDesktop && !!values);
    return needsOwnHost ? isOwnHost || admin : id === "host" || values !== null;
  });
  const page = pages.find(({ id }) => id === chosen) ?? (isOwnHost || admin ? pages[0] : pages.at(-1));

  const useServer = admin && ((page?.needsOwnHost && (page.id !== "voice" || !!saved)) || page?.id === "host" || page?.id === "remote");
  const shown = saved && values ? { ...values, ...saved, mode: "remote" as const } : values;
  const needsLoad = admin && page?.needsOwnHost && page.id !== "voice" && !saved;
  /** Kept on this computer, though the host does some of the work. */
  const isKeptHere = page?.id === "voice" || page?.id === "watch";
  const restartServer = async () => {
    if (!window.confirm("重新啟動伺服器會暫時中斷所有連線，確定要繼續嗎？")) return;
    try {
      await request({ type: "settings.restart" });
      setRestart(false);
      setProblem("");
    } catch (error) {
      setProblem(String(error));
    }
  };

  return (
    <Dialog className="settings" label="設定" onClose={() => openSettings(false)}>
      <nav className="settings-nav" aria-label="設定分類">
        <div className="settings-title">
          <h2 className="dialog-title">設定</h2>
          <span className="settings-version" title="Loki 用戶端版本">v{clientVersion}</span>
        </div>
        {pages.map(({ id, name, icon }) => (
          <button
            key={id}
            type="button"
            className="settings-tab"
            aria-current={id === page?.id ? "page" : undefined}
            onClick={() => setChosen(id)}
          >
            <Icon name={icon} />
            {name}
          </button>
        ))}
      </nav>
      <button
        type="button"
        className="icon-button settings-close"
        aria-label="關閉設定"
        onClick={() => openSettings(false)}
      >
        <Icon name="close" />
      </button>
      <div className="settings-page">
        {page?.id !== "update" && <UpdateCountdown />}
        <div className="settings-body" key={page?.id} data-page={page?.id}>
          {remote && !admin && page?.id === "host" && <ServerGrant />}
          {useServer && (!isKeptHere || needsLoad || restart || problem) && (
            <section className="server-summary">
              <div className="settings-headline server-heading">
                <h3 className="settings-heading">伺服器 · {welcome?.host_name}</h3>
                {restart && <button className="button button-key button-small" onClick={() => void restartServer()}>重新啟動套用</button>}
              </div>
              <p className="setting-note">{restart ? "已儲存到伺服器。重啟後所有裝置都會套用。" : "變更會影響這台伺服器上的所有裝置。"}</p>
              {problem && <p role="alert" className="settings-error">{problem}</p>}
              {problem && <button className="button" onClick={() => setRevision(revision + 1)}>重新讀取</button>}
              {needsLoad && !problem && <p role="status">正在讀取伺服器設定…</p>}
            </section>
          )}
          {page?.id === "debug" ? <DebugConsole /> : page?.id === "remote" ? (
            <>
              {admin && <RemoteSettings />}
              <VramBudgetSection />
              {isDesktop && (values ? <StressSection watch={values.watch} />
                : <p className="setting-note" role="status">正在讀取本機的看圖設定…</p>)}
            </>
          ) : page && (page.id === "update" || values || !isDesktop || saved) && !needsLoad && (
            <HostForms.Provider value={useServer ? context : null}>
              <PageBody page={page.id} values={useServer && page.id !== "host" ? shown : values}
                saveAvatar={saveAvatar}
                adopt={useServer ? () => undefined : adopt} reload={reload} />
            </HostForms.Provider>
          )}
        </div>
      </div>
    </Dialog>
  );
}

function PageBody({
  page,
  values,
  saveAvatar,
  adopt,
  reload,
}: {
  page: Page;
  values: Values | null;
  saveAvatar(avatar: AvatarSettings): Promise<void>;
  adopt(session: Session): void;
  reload(): void;
}) {
  const isOwner = useLoki((state) => state.welcome?.owner === true);
  const manages = useLoki((state) => state.welcome?.can_configure === true);
  if (page === "startup") return <StartupSection />;
  if (page === "update") return <UpdateSection />;
  if (page === "tools") return <ToolsSection />;
  if (page === "audience") return <AudienceSection />;
  if (values && page === "model") return <>
    <ModelSection saved={values.model} onApplied={adopt} />
    <CompressionSection />
  </>;
  if (values && page === "quick") {
    return <>
      <PrivacyControl />
      <QuickSection saved={values.shortcut} savedProblem={values.shortcut_problem} onSaved={reload} />
    </>;
  }
  if (values && page === "theme") {
    return <ThemeSection avatar={values.avatar} saveAvatar={saveAvatar} onApplied={adopt} />;
  }
  if (page === "voice" && !isDesktop) {
    return (
      <section className="settings-section">
        <h3 className="settings-heading">朗讀 · 這台裝置</h3>
        <ReadingLanguage />
        <VoiceSamples />
        <p className="setting-note">請用對話頁的朗讀按鈕開啟自動朗讀。</p>
      </section>
    );
  }
  if (values && page === "voice") {
    return (
      <>
        <VoiceSection saved={values.voice} onSaved={reload} />
        {values.mode === "remote" && <p className="setting-note">{manages
          ? "以下聽寫設定由伺服器負責，儲存後需重啟伺服器。"
          : "聽寫由伺服器處理，需管理權限才能修改。"}</p>}
        {values.mode === "embedded" || (manages && "helpers" in values) ? (
          <HearingSection saved={values.hearing} onApplied={adopt} />
        ) : (
          <section className="settings-section">
            <h3 className="settings-heading">麥克風與喚醒 · 這台電腦</h3>
            <DeviceAudio microphone />
          </section>
        )}
      </>
    );
  }
  if (values && page === "search") return <SearchSection saved={values.search} onApplied={adopt} />;
  if (values && page === "files") return <FileSection saved={values.files} onApplied={adopt} />;
  if (values && page === "commands") return <CommandSection values={values} onApplied={adopt} />;
  if (values && page === "watch") return <WatchSection values={values} />;
  if (values && page === "memory") {
    return <MemorySection values={values} canManage={isOwner || manages} onApplied={adopt} />;
  }
  return (
    <>
      <HostSection values={values} onChanged={adopt} />
      {values?.mode === "embedded" && <ServerConsole onChanged={adopt} />}
      {values && (values.mode === "embedded" || manages) && (
        <DeviceSection values={values} canManage={isOwner || manages} onChanged={adopt} />
      )}
      {values?.mode === "embedded" && (
        <section className="settings-section">
          <div className="rows">
            <div className="setting-row">
              <div>
                <p className="setting-name">設定檔與預設個性</p>
                <p className="setting-note data">config.toml、personality.md</p>
              </div>
              <button type="button" className="button" onClick={() => void openDataFolder()}>
                <Icon name="folder" size={16} />
                開啟資料夾
              </button>
            </div>
            <div className="setting-row">
              <p className="setting-name">認識 Loki</p>
              <button type="button" className="button" onClick={openWelcome}>
                重新看一次引導
              </button>
            </div>
          </div>
        </section>
      )}
    </>
  );
}
