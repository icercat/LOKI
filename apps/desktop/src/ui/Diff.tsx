import { memo } from "react";

const KINDS: Record<string, { name: string; sign: string }> = {
  "+": { name: "is-added", sign: "+" },
  "-": { name: "is-removed", sign: "−" },
  "@": { name: "is-gap", sign: "" },
};

/** The changed lines of a file with a few around them. The sign stays, so
 *  nobody has to tell the colours apart. */
export const Diff = memo(function Diff({ text }: { text: string }) {
  const lines = text.replace(/\n$/, "").split("\n");
  return (
    // Focusable, so that the keyboard can scroll it.
    <div className="diff data" role="region" aria-label="修改內容" tabIndex={0}>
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
