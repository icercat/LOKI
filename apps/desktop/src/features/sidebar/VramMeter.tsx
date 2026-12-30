import { useEffect, useState } from "react";
import { isDesktop, localVram } from "../../lib/platform";
import { cardMemory } from "../../lib/sizes";
import { useLoki } from "../../state/store";
import { Meter } from "../../ui/Meter";

/** From here on the next model may not fit. */
const TIGHT = 0.92;

type Card = NonNullable<Awaited<ReturnType<typeof localVram>>>;

function Usage({ vram, label }: { vram: Card; label?: string }) {
  const isTight = vram.used_mb >= vram.total_mb * TIGHT;
  const text = vram.total_mb < 1024
    ? `${vram.used_mb} / ${vram.total_mb} MiB`
    : `${cardMemory(vram.used_mb)} / ${Math.round(vram.total_mb / 1024)} GB`;
  return (
    <div className="vram" title={label ? `${label} VRAM · ${vram.card}${isTight ? " · 快滿了" : ""}` : vram.card}>
      <span className="vram-text">
        <span>{label ?? (isTight ? "顯示記憶體快滿了" : "顯示記憶體")}</span>
        <span className="vram-amount">{text}</span>
      </span>
      <Meter
        label={label ? `${label} VRAM` : "顯示記憶體"}
        value={vram.used_mb}
        max={vram.total_mb}
        text={text}
        isTight={isTight}
      />
    </div>
  );
}

/** Poll only when the host is on another machine. Do not overlap driver queries. */
export function VramMeter() {
  const server = useLoki((state) => state.status?.vram);
  const remote = useLoki((state) => state.session?.mode === "remote");
  const [local, setLocal] = useState<Card | null>(null);
  useEffect(() => {
    if (!remote || !isDesktop) return;
    let closed = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const refresh = async () => {
      const value = await localVram().catch(() => null);
      if (closed) return;
      setLocal(value);
      timer = setTimeout(refresh, value ? 3000 : 30000);
    };
    void refresh();
    return () => {
      closed = true;
      clearTimeout(timer);
    };
  }, [remote]);
  if (!remote) return server ? <Usage vram={server} /> : null;
  return (
    <>
      {local && <Usage vram={local} label="本機" />}
      {isDesktop && !local && <div className="vram"><span className="vram-text"><span>本機</span><span>無法讀取</span></span></div>}
      {server && <Usage vram={server} label="伺服器" />}
    </>
  );
}
