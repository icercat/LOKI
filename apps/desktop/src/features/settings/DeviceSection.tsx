import { useRemoteForms } from "./HostForms";
import { type FormEvent, useCallback, useEffect, useState } from "react";
import type { Device } from "../../protocol/Device";
import { clock } from "../../lib/format";
import { type Session, type Settings, setSharing } from "../../lib/platform";
import { request } from "../../state/store";
import { CopyButton } from "../../ui/CopyButton";

interface Props {
  values: Settings;
  /** Needs a running host; sharing itself can be changed without one. */
  canManage: boolean;
  onChanged(session: Session): void;
}

export function DeviceSection({ values, canManage, onChanged }: Props) {
  const remote = useRemoteForms();
  const [devices, setDevices] = useState<readonly Device[]>([]);
  const [added, setAdded] = useState<{ name: string; token: string } | null>(null);
  const [name, setName] = useState("");
  const [isBusy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    const answer = await request({ type: "device.list" });
    if (answer.type === "device.list") setDevices(answer.data.items);
  }, []);
  useEffect(() => {
    if (canManage) refresh().catch(() => undefined);
  }, [canManage, refresh]);

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setProblem(null);
    try {
      await action();
    } catch (error) {
      setProblem(typeof error === "string" ? error : "主機無法完成這個動作");
    } finally {
      setBusy(false);
    }
  };

  const add = (event: FormEvent) => {
    event.preventDefault();
    void run(async () => {
      const answer = await request({ type: "device.add", data: { name } });
      if (answer.type !== "device.added") return;
      setAdded({ name: answer.data.device.name, token: answer.data.token });
      setName("");
      await refresh();
    });
  };

  const remove = (id: string) =>
    run(async () => {
      await request({ type: "device.revoke", data: { id } });
      await refresh();
    });

  return (
    <section className="settings-section" aria-labelledby="devices-heading">
      <h3 className="settings-heading" id="devices-heading">
        其他裝置
      </h3>
      <div className="rows">
        {values.mode === "embedded" && (
        <div className="setting-row">
          <div>
            <p className="setting-name" id="sharing">
              允許區網連線
            </p>
            <p className="setting-note">
              {values.sharing ? (
                <span className="data">{values.addresses.join("、")}</span>
              ) : (
                "內容未加密，限可信任的網路"
              )}
            </p>
          </div>
          <button
            type="button"
            className="switch"
            role="switch"
            aria-checked={values.sharing}
            aria-labelledby="sharing"
            disabled={isBusy}
            onClick={() => run(async () => onChanged(await setSharing(!values.sharing)))}
          />
        </div>
        )}
        {devices.map((device) => (
          <div className="setting-row" key={device.id}>
            <div>
              <p className="setting-name">{device.name}</p>
              {values.mode === "embedded" && (
                <code className="data server-grant">config set server.settings_device {device.id}</code>
              )}
              <p className="setting-note">
                {device.online
                  ? "已連線"
                  : device.last_seen_at
                    ? `上次連線 ${clock(device.last_seen_at)}`
                    : "尚未連線"}
              </p>
            </div>
            <button
              type="button"
              className="button button-small"
              disabled={isBusy || (remote !== null && device.id === remote.deviceId)}
              onClick={() => void remove(device.id)}
            >
              移除
            </button>
          </div>
        ))}
      </div>
      {problem && (
        <p className="settings-error" role="alert">
          {problem}
        </p>
      )}
      {added && (
        <div className="token">
          <p className="setting-name">「{added.name}」的權杖，只顯示這一次</p>
          <code>{added.token}</code>
          <div>
            <CopyButton label="複製權杖" text={added.token} />
          </div>
        </div>
      )}
      {canManage && (
        <form className="inline-form" onSubmit={add}>
          <input
            className="input"
            value={name}
            aria-label="裝置名稱"
            placeholder="裝置名稱"
            maxLength={40}
            onChange={(event) => setName(event.target.value)}
          />
          <button type="submit" className="button" disabled={!name.trim() || isBusy}>
            新增裝置
          </button>
        </form>
      )}
    </section>
  );
}
