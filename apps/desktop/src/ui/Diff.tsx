import { memo, useCallback, useLayoutEffect, useRef, useState } from "react";

const KINDS: Record<string, { name: string; sign: string }> = {
  "+": { name: "is-added", sign: "+" },
  "-": { name: "is-removed", sign: "−" },
  "@": { name: "is-gap", sign: "" },
};

/** As high as `.diff-more`, which hides what it lies on. */
const MORE_PX = 28;

/** Counts the lines that are not in sight yet, or only in part. */
function useBelow() {
  const box = useRef<HTMLDivElement>(null);
  const [below, setBelow] = useState(0);
  const measure = useCallback(() => {
    const element = box.current;
    if (!element) return;
    const end = element.scrollTop + element.clientHeight;
    const lines = [...element.children] as HTMLElement[];
    // A pixel less, because some screens round.
    const endOf = (line: HTMLElement) => line.offsetTop + line.offsetHeight - 1;
    const last = lines.at(-1);
    const isAllSeen = !last || endOf(last) <= end;
    setBelow(isAllSeen ? 0 : lines.filter((line) => endOf(line) > end - MORE_PX).length);
  }, []);
  useLayoutEffect(() => {
    measure();
    if (!box.current || typeof ResizeObserver === "undefined") return;
    const watcher = new ResizeObserver(measure);
    watcher.observe(box.current);
    return () => watcher.disconnect();
  }, [measure]);
  return { box, below, measure };
}

/** The changed lines of a file with a few around them. The sign stays, so
 *  nobody has to tell the colours apart. What is further down is announced:
 *  nobody should agree to lines they did not know of. */
export const Diff = memo(function Diff({ text }: { text: string }) {
  const { box, below, measure } = useBelow();
  const lines = text.replace(/\n$/, "").split("\n");
  const goOn = () => box.current?.scrollBy({ top: box.current.clientHeight * 0.8 });
  return (
    <div className="diff">
      {/* Focusable, so that the keyboard can scroll it. */}
      <div
        className="diff-lines data"
        ref={box}
        role="region"
        aria-label="修改內容"
        tabIndex={0}
        onScroll={measure}
      >
        {lines.map((line, place) => {
          const { name, sign } = KINDS[line[0] ?? ""] ?? { name: "", sign: "" };
          return (
            // A diff never changes, so its order is its identity.
            <div key={place} className={`diff-line ${name}`}>
              <span className="diff-sign">{sign}</span>
              <span className="diff-text">{name === "is-gap" ? "⋯" : line.slice(1)}</span>
            </div>
          );
        })}
      </div>
      {below > 0 && (
        <button type="button" className="diff-more" onClick={goOn}>
          下面還有 {below} 行
        </button>
      )}
    </div>
  );
});

/** How much a file grows and shrinks. */
export function Extent({ added, removed }: { added: number; removed: number }) {
  return (
    <span className="extent">
      {added > 0 && <span className="extent-added">+{added}</span>}
      {removed > 0 && <span className="extent-removed">−{removed}</span>}
    </span>
  );
}
