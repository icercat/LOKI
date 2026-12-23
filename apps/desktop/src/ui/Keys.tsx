import { IS_MAC, keycaps } from "../lib/accelerator";

export function Keys({ shortcut }: { shortcut: string }) {
  return (
    <span className="keys">
      {keycaps(shortcut, IS_MAC).map((cap, place) => (
        <kbd key={place}>{cap}</kbd>
      ))}
    </span>
  );
}
