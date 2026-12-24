import { useCallback, useEffect, useId, useState } from "react";
import { findHosts, type FoundHost } from "../../lib/platform";
import { Icon } from "../../ui/Icon";

interface Props {
  /** The address in the form, which may be one of these. */
  chosen: string;
  onPick(address: string): void;
}

/** Hosts on the same network. Looks by itself as soon as it is shown. */
export function NearbyHosts({ chosen, onPick }: Props) {
  const id = useId();
  const [hosts, setHosts] = useState<readonly FoundHost[]>([]);
  const [isLooking, setLooking] = useState(true);
  const [problem, setProblem] = useState<string | null>(null);

  const look = useCallback(async () => {
    setLooking(true);
    setProblem(null);
    try {
      setHosts(await findHosts());
    } catch (error) {
      setHosts([]);
      setProblem(String(error));
    } finally {
      setLooking(false);
    }
  }, []);
  useEffect(() => void look(), [look]);

  return (
    <div className="nearby" role="group" aria-labelledby={id}>
      <div className="settings-headline">
        <p className="field-label" id={id}>
          附近的主機
        </p>
        <button
          type="button"
          className="button button-small"
          aria-disabled={isLooking}
          onClick={() => {
            if (!isLooking) void look();
          }}
        >
          重新尋找
        </button>
      </div>
      {hosts.length > 0 ? (
        <ul className="rows">
          {hosts.map(({ name, address }) => (
            <li key={address}>
              <button
                type="button"
                className="setting-row nearby-host"
                aria-pressed={address === chosen.trim()}
                onClick={() => onPick(address)}
              >
                <span className="setting-name">{name}</span>
                <span className="setting-note data">{address}</span>
                <Icon name="check" size={16} />
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <p className={problem ? "settings-error" : "setting-note"} role="status">
          {isLooking
            ? "尋找中…"
            : (problem ??
              "沒有找到主機，請確認兩台電腦在同一個網路，而且另一台已開啟「允許區網連線」")}
        </p>
      )}
    </div>
  );
}
