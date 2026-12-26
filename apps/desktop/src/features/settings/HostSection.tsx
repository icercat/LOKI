import { type FormEvent, useRef, useState } from "react";
import {
  hostUrl,
  isDesktop,
  type Session,
  type Settings,
  useEmbeddedHost,
  useRemoteHost,
} from "../../lib/platform";
import { openSettings, useLoki } from "../../state/store";
import { Segments } from "../../ui/Segments";
import { NearbyHosts } from "./NearbyHosts";

type Mode = Settings["mode"];

const MODES: readonly { value: Mode; label: string }[] = [
  { value: "embedded", label: "這台電腦" },
  { value: "remote", label: "另一台主機" },
];

interface Props {
  values: Settings | null;
  onChanged(session: Session): void;
}

export function HostSection({ values, onChanged }: Props) {
  const serverVersion = useLoki(state =>
    state.link === "online" && state.session?.mode === "remote" ? state.status?.version : undefined);
  const [mode, setMode] = useState<Mode>(values?.mode ?? "remote");
  const [address, setAddress] = useState(values?.remote_url ?? "");
  const [token, setToken] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const tokenField = useRef<HTMLInputElement>(null);

  const choose = async (next: Mode) => {
    setMode(next);
    setProblem(null);
    if (next === "embedded" && values?.mode !== "embedded") {
      try {
        onChanged(await useEmbeddedHost());
      } catch (error) {
        setProblem(String(error));
      }
    }
  };

  const pick = (found: string) => {
    setAddress(found);
    setProblem(null);
    tokenField.current?.focus();
  };

  const connectRemote = async (event: FormEvent) => {
    event.preventDefault();
    const url = hostUrl(address);
    if (!url) {
      setProblem("位址格式不正確，例如 192.168.1.5:25654");
      return;
    }
    try {
      onChanged(await useRemoteHost(url, token.trim()));
      openSettings(false);
    } catch (error) {
      setProblem(String(error));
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
      {mode === "remote" && (
        <form className="settings-form" onSubmit={(event) => void connectRemote(event)}>
          <label className="field">
            <span className="field-label">位址</span>
            <input
              className="input data"
              value={address}
              placeholder="192.168.1.5:25654"
              spellCheck={false}
              onChange={(event) => setAddress(event.target.value)}
            />
          </label>
          <label className="field">
            <span className="field-label">權杖</span>
            <input
              ref={tokenField}
              className="input data"
              type="password"
              autoComplete="off"
              value={token}
              placeholder="在主機上新增裝置後取得"
              onChange={(event) => setToken(event.target.value)}
            />
          </label>
          <div className="settings-actions">
            <button
              type="submit"
              className="button button-key"
              disabled={!address.trim() || !token.trim()}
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
