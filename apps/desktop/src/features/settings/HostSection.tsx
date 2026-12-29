import { type FormEvent, useRef, useState } from "react";
import {
  hostUrl,
  isDesktop,
  type Session,
  type Settings,
  useEmbeddedHost,
  useRemoteHost,
} from "../../lib/platform";
import { connect, openSettings, useLoki } from "../../state/store";
import { Segments } from "../../ui/Segments";
import { NearbyHosts } from "./NearbyHosts";
import { tailscaleTarget } from "./tailscale";

type Mode = Settings["mode"] | "tailscale";

const MODES: readonly { value: Mode; label: string }[] = [
  { value: "embedded", label: "這台電腦" },
  { value: "remote", label: "另一台主機" },
  { value: "tailscale", label: "Tailscale" },
];

interface Props {
  values: Settings | null;
  onChanged(session: Session): void;
}

export function HostSection(props: Props) {
  // A host change elsewhere must also discard any partially entered credentials.
  const { values } = props;
  return <HostPicker key={`${values?.mode}:${values?.remote_url}`} {...props} />;
}

function HostPicker({ values, onChanged }: Props) {
  const serverVersion = useLoki(state =>
    state.link === "online" && state.session?.mode === "remote" ? state.status?.version : undefined);
  // Settings suppresses onChanged for remote admin forms. Switching hosts
  // still needs a fresh connection and a new welcome from the selected host.
  const managing = useLoki(state => state.session?.mode === "remote" && state.welcome?.can_configure);
  const adopt = managing ? connect : onChanged;
  const saved = values?.remote_url ?? "";
  const savedMode = isDesktop && tailscaleTarget(saved)?.url ? "tailscale" : "remote";
  const [mode, setMode] = useState<Mode>(values?.mode === "embedded" ? "embedded" : savedMode);
  const [address, setAddress] = useState(saved);
  const [domain, setDomain] = useState("");
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const tokenField = useRef<HTMLInputElement>(null);
  const tailscale = mode === "tailscale";
  const target = tailscale ? tailscaleTarget(address, domain) : null;
  const url = tailscale ? target?.url : hostUrl(address);

  const editAddress = (next: string) => {
    setAddress(next);
    setToken("");
    setProblem(null);
  };

  const choose = async (next: Mode) => {
    if (busy || next === mode) return;
    editAddress(next === savedMode ? saved : "");
    setDomain("");
    if (next === "embedded" && values?.mode !== "embedded") {
      setBusy(true);
      try {
        adopt(await useEmbeddedHost());
      } catch (error) {
        setProblem(String(error));
        return;
      } finally {
        setBusy(false);
      }
    }
    setMode(next);
  };

  const pick = (found: string) => {
    if (busy) return;
    editAddress(found);
    tokenField.current?.focus();
  };

  const connectRemote = async (event: FormEvent) => {
    event.preventDefault();
    if (busy || !token.trim()) return;
    if (!url) {
      if (!tailscale) setProblem("位址格式不正確，例如 192.168.1.5:25654");
      return;
    }
    setBusy(true);
    setProblem(null);
    setToken("");
    try {
      adopt(await useRemoteHost(url, token.trim()));
      openSettings(false);
    } catch (error) {
      setProblem(String(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="settings-section" aria-labelledby="host-heading">
      <h3 className="settings-heading" id="host-heading">
        主機
      </h3>
      {serverVersion && <p className="setting-note">已連線的伺服器版本 v{serverVersion}</p>}
      {isDesktop && (
        <Segments
          role="radio"
          label="主機位置"
          options={MODES}
          value={mode}
          onChange={(next) => void choose(next)}
        />
      )}
      {isDesktop && mode === "remote" && <NearbyHosts chosen={address} onPick={pick} />}
      {mode !== "embedded" && (
        <form key={mode} className="settings-form" onSubmit={(event) => void connectRemote(event)}>
          {tailscale && (
            <p className="setting-note">
              請先在兩台裝置安裝並連上 Tailscale，確認能互相連線。
              請在 Tailscale 核對主機位址，再重新輸入 Loki 裝置權杖。
              Loki 只檢查位址格式，無法驗證實際路由或加密狀態，也不會變更伺服器設定。
            </p>
          )}
          <label className="field">
            <span className="field-label">位址</span>
            <input
              className="input data"
              value={address}
              placeholder={tailscale ? "Tailscale IP 或 MagicDNS 名稱，可加連接埠" : "192.168.1.5:25654"}
              disabled={busy}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => editAddress(event.target.value)}
            />
          </label>
          {target?.short && (
            <label className="field">
              <span className="field-label">MagicDNS 網域</span>
              <input
                className="input data"
                placeholder="填入所屬網路的完整網域，結尾為 .ts.net"
                value={domain}
                disabled={busy}
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => {
                  setDomain(event.target.value);
                  setToken("");
                  setProblem(null);
                }}
              />
            </label>
          )}
          {tailscale && address.trim() && (
            target?.url ? (
              <p className="setting-note">權杖將送往 <bdi className="data">{target.url}</bdi></p>
            ) : target?.short && !domain.trim() ? (
              <p className="setting-note">使用短名時需補上網域，以免連到區網內的同名主機。</p>
            ) : (
              <p className="settings-error" role="alert">
                {target?.short ? "請核對 MagicDNS 網域，應以 .ts.net 結尾。" : "請輸入有效的 Tailscale IP 或 MagicDNS 名稱及連接埠。"}
              </p>
            )
          )}
          <label className="field">
            <span className="field-label">權杖</span>
            <input
              ref={tokenField}
              className="input data"
              type="password"
              autoComplete="off"
              disabled={busy || (tailscale && !url)}
              value={token}
              placeholder="在主機上新增裝置後取得"
              onChange={(event) => setToken(event.target.value)}
            />
          </label>
          <div className="settings-actions">
            <button
              type="submit"
              className="button button-key"
              disabled={busy || !address.trim() || !token.trim() || (tailscale && !url)}
            >
              連線
            </button>
          </div>
        </form>
      )}
      {problem && (
        <p className="settings-error" role="alert">
          {problem}
        </p>
      )}
    </section>
  );
}
