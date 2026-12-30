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
import { useApply } from "./useApply";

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
  const { apply, isApplying: busy, problem, forget } = useApply(managing ? connect : onChanged);
  const saved = values?.remote_url ?? "";
  const [previous] = useState(() => isDesktop ? tailscaleTarget(saved) : null);
  const savedMode = previous?.url ? "tailscale" : "remote";
  const [mode, setMode] = useState<Mode>(values?.mode === "embedded" ? "embedded" : savedMode);
  const [address, setAddress] = useState(saved);
  const [domain, setDomain] = useState(previous?.domain ?? "");
  const [token, setToken] = useState("");
  const [invalidAddress, setInvalidAddress] = useState(false);
  const tokenField = useRef<HTMLInputElement>(null);
  const tailscale = mode === "tailscale";
  const target = tailscale ? tailscaleTarget(address, domain) : null;
  const locked = busy || (tailscale && !target?.url);

  const editTarget = (next: string, suffix = domain) => {
    setAddress(next);
    setDomain(suffix);
    setToken("");
    setInvalidAddress(false);
    forget();
  };

  const choose = async (next: Mode) => {
    if (busy || next === mode) return;
    if (next === "embedded" && values?.mode !== "embedded") {
      setToken("");
      if (!(await apply(useEmbeddedHost))) return;
    }
    editTarget(next === savedMode ? saved : "", next === "tailscale" ? previous?.domain ?? "" : "");
    setMode(next);
  };

  const pick = (found: string) => {
    if (busy) return;
    editTarget(found);
    tokenField.current?.focus();
  };

  const connectRemote = async (event: FormEvent) => {
    event.preventDefault();
    if (locked || !token.trim()) return;
    const url = tailscale ? target?.url : hostUrl(address);
    if (!url) {
      setInvalidAddress(true);
      return;
    }
    setToken("");
    if (await apply(() => useRemoteHost(url, token.trim()))) openSettings(false);
  };

  return (
    <section className="settings-section" aria-labelledby="host-heading">
      <h3 className="settings-heading" id="host-heading">
        主機 · Qwen 預覽版
      </h3>
      <p className="setting-note">
        預覽版區網連接埠為 25655，請使用預覽版主機核發的裝置權杖。預設與同一 Windows 帳號的穩定版共用已結束的對話、個人記憶和知識。刪除也會同步，設定和配對各自保留。
      </p>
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
              請先在兩台裝置安裝並連上 Tailscale。核對主機位址後，重新輸入 Loki 裝置權杖。
              Loki 只檢查位址格式，無法驗證路由或加密狀態，也不會變更伺服器設定。
            </p>
          )}
          <label className="field">
            <span className="field-label">位址</span>
            <input
              className="input data"
              value={address}
              placeholder={tailscale ? "Tailscale IP 或 MagicDNS 名稱，可加連接埠" : "192.168.1.5:25655"}
              disabled={busy}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => editTarget(event.target.value)}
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
                onChange={(event) => editTarget(address, event.target.value)}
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
                {target?.short ? "請核對 MagicDNS 網域，應以 .ts.net 結尾。" : "請核對 Tailscale IP 或 MagicDNS 名稱。連接埠可省略。"}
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
              disabled={locked}
              value={token}
              placeholder="在主機上新增裝置後取得"
              onChange={(event) => setToken(event.target.value)}
            />
          </label>
          <details className="setting-note">
            <summary>如何取得 Loki 配對權杖？</summary>
            <p>在提供服務的電腦開啟「設定 → 主機與裝置 → 這台電腦」。在「其他裝置」允許區網連線，輸入裝置名稱，按「新增裝置」和「複製權杖」，回到這裡貼上。</p>
            <p>舊版獨立 Server 可在程式所在資料夾執行 <code className="data">.\loki-server.exe device add MyClient</code>，第二行就是權杖。</p>
            <p>權杖只顯示一次，遺失請重新新增裝置。裝置 ID 和 Tailscale 金鑰都不能用來配對。</p>
          </details>
          <div className="settings-actions">
            <button
              type="submit"
              className="button button-key"
              disabled={locked || !address.trim() || !token.trim()}
            >
              連線
            </button>
          </div>
        </form>
      )}
      {(problem || invalidAddress) && (
        <p className="settings-error" role="alert">
          {problem ?? "位址格式不正確，例如 192.168.1.5:25655"}
        </p>
      )}
    </section>
  );
}
