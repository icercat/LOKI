import { useEffect, useState } from "react";
import {
  isDesktop,
  loadSettings,
  openDataFolder,
  type Session,
  type Settings as Values,
} from "../../lib/platform";
import { connect, openSettings, useLoki } from "../../state/store";
import { Dialog } from "../../ui/Dialog";
import { Icon } from "../../ui/Icon";
import { DeviceSection } from "./DeviceSection";
import { HostSection } from "./HostSection";
import { ModelSection } from "./ModelSection";

export function Settings() {
  const [values, setValues] = useState<Values | null>(null);
  const isOwner = useLoki((state) => state.welcome?.owner === true);

  const reload = () => {
    if (isDesktop) void loadSettings().then(setValues);
  };
  useEffect(reload, []);

  const adopt = (session: Session) => {
    connect(session);
    reload();
  };

  return (
    <Dialog className="settings" label="設定" onClose={() => openSettings(false)}>
      <header className="settings-bar">
        <h2 className="dialog-title">設定</h2>
        <button
          type="button"
          className="icon-button"
          aria-label="關閉設定"
          onClick={() => openSettings(false)}
        >
          <Icon name="close" />
        </button>
      </header>
      <div className="settings-body">
        {values?.mode === "embedded" && <ModelSection saved={values.model} onApplied={adopt} />}
        {(values || !isDesktop) && <HostSection values={values} onChanged={adopt} />}
        {values?.mode === "embedded" && (
          <DeviceSection values={values} canManage={isOwner} onChanged={adopt} />
        )}
        {values && (
          <section className="settings-section">
            <div className="setting-row">
              <div>
                <p className="setting-name">個性與設定檔</p>
                <p className="setting-note data">personality.md、config.toml</p>
              </div>
              <button type="button" className="button" onClick={() => void openDataFolder()}>
                開啟資料夾
              </button>
            </div>
          </section>
        )}
      </div>
    </Dialog>
  );
}
