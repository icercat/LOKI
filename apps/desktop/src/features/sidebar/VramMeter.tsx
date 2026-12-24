import { cardMemory } from "../../lib/sizes";
import { useLoki } from "../../state/store";
import { Meter } from "../../ui/Meter";

/** From here on the next model may not fit. */
const TIGHT = 0.92;

/** How full the graphics card of the host is. */
export function VramMeter() {
  const vram = useLoki((state) => state.status?.vram);
  if (!vram) return null;
  const isTight = vram.used_mb >= vram.total_mb * TIGHT;
  const text = `${cardMemory(vram.used_mb)} / ${Math.round(vram.total_mb / 1024)} GB`;
  return (
    <div className="vram" title={vram.card}>
      <span className="vram-text">
        <span>{isTight ? "顯示記憶體快滿了" : "顯示記憶體"}</span>
        <span className="vram-amount">{text}</span>
      </span>
      <Meter
        label="顯示記憶體"
        value={vram.used_mb}
        max={vram.total_mb}
        text={text}
        isTight={isTight}
      />
    </div>
  );
}
