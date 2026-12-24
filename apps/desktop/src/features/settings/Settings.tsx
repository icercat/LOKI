import { useEffect, useState } from "react";
import {
  isDesktop,
  loadSettings,
  openDataFolder,
  type Session,
  type Settings as Values,
} from "../../lib/platform";
import { connect, openSettings, useLoki } from "../../state/store";
import { openWelcome } from "../../state/welcome";
import { Dialog } from "../../ui/Dialog";
import { Icon, type IconName } from "../../ui/Icon";
import { CommandSection } from "./CommandSection";
import { DeviceSection } from "./DeviceSection";
import { FileSection } from "./FileSection";
import { HearingSection } from "./HearingSection";
import { HostSection } from "./HostSection";
import { MemorySection } from "./MemorySection";
import { ModelSection } from "./ModelSection";
import { QuickSection } from "./QuickSection";
import { RemoteSettings } from "./RemoteSettings";
import { SearchSection } from "./SearchSection";
import { ThemeSection } from "./ThemeSection";
import { UsageChoice } from "./UsageChoice";
import { VoiceSection } from "./VoiceSection";
import { WatchSection } from "./WatchSection";

type Page =
  | "model"
  | "theme"
  | "memory"
  | "voice"
  | "search"
  | "files"
  | "commands"
  | "watch"
  | "quick"
  | "remote"
  | "host";

/** Embedded controls use desktop commands. Remote settings use the active socket. */
const PAGES: readonly { id: Page; name: string; icon: IconName; needsOwnHost?: boolean }[] = [
  { id: "model", name: "模型", icon: "model", needsOwnHost: true },
  { id: "theme", name: "主題", icon: "theme" },
  { id: "memory", name: "記憶", icon: "memory", needsOwnHost: true },
  { id: "voice", name: "語音", icon: "voice", needsOwnHost: true },
  { id: "search", name: "搜尋", icon: "search", needsOwnHost: true },
  { id: "files", name: "檔案", icon: "file", needsOwnHost: true },
  { id: "commands", name: "執行指令", icon: "terminal", needsOwnHost: true },
  { id: "watch", name: "看螢幕", icon: "eye", needsOwnHost: true },
  { id: "quick", name: "快速對話", icon: "keys" },
  { id: "remote", name: "伺服器設定", icon: "devices" },
  { id: "host", name: "主機與裝置", icon: "devices" },
];

export function Settings() {
  const [values, setValues] = useState<Values | null>(null);
  const [chosen, setChosen] = useState<Page | null>(null);

  const reload = () => {
    if (isDesktop) void loadSettings().then(setValues);
  };
  // Every change of the host comes with a new session.
  const session = useLoki((state) => state.session);
  useEffect(reload, [session]);
  const adopt = (session: Session) => connect(session);

  const isOwnHost = values?.mode === "embedded";
  const canConfigure = useLoki((state) => state.welcome?.can_configure === true);
  const pages = PAGES.filter(({ id, needsOwnHost }) => {
    if (id === "remote") return session?.mode === "remote" && canConfigure;
    return needsOwnHost ? isOwnHost : id === "host" || values !== null;
  });
  const page = pages.find(({ id }) => id === chosen) ?? (isOwnHost ? pages[0] : pages.at(-1));

  return (
    <Dialog className="settings" label="設定" onClose={() => openSettings(false)}>
      <nav className="settings-nav" aria-label="設定分類">
        <h2 className="dialog-title">設定</h2>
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
        <div className="settings-body" key={page?.id}>
          {(values || !isDesktop) && page && (
            <PageBody page={page.id} values={values} adopt={adopt} reload={reload} />
          )}
        </div>
      </div>
    </Dialog>
  );
}

function PageBody({
  page,
  values,
  adopt,
  reload,
}: {
  page: Page;
  values: Values | null;
  adopt(session: Session): void;
  reload(): void;
}) {
  const isOwner = useLoki((state) => state.welcome?.owner === true);
  if (page === "remote") return <RemoteSettings />;
  if (values && page === "model") return <ModelSection saved={values.model} onApplied={adopt} />;
  if (values && page === "quick") {
    return <QuickSection saved={values.shortcut} savedProblem={values.shortcut_problem} onSaved={reload} />;
  }
  if (values && page === "theme") return <ThemeSection avatar={values.avatar} onApplied={adopt} />;
  if (values && page === "voice") {
    return (
      <>
        <VoiceSection saved={values.voice} onApplied={adopt} />
        <HearingSection saved={values.hearing} onApplied={adopt} />
      </>
    );
  }
  if (values && page === "search") return <SearchSection saved={values.search} onApplied={adopt} />;
  if (values && page === "files") return <FileSection saved={values.files} onApplied={adopt} />;
  if (values && page === "commands") return <CommandSection values={values} onApplied={adopt} />;
  if (values && page === "watch") return <WatchSection values={values} />;
  if (values && page === "memory") {
    return <MemorySection values={values} canManage={isOwner} onApplied={adopt} />;
  }
  return (
    <>
      <HostSection values={values} onChanged={adopt} />
      {values?.mode === "embedded" && (
        <DeviceSection values={values} canManage={isOwner} onChanged={adopt} />
      )}
      {values && (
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
      <UsageChoice />
    </>
  );
}
