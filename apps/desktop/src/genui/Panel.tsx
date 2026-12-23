import type { ReactNode } from "react";

interface Props {
  kind: string;
  /** Written on the tray, above the card. */
  title?: string;
  /** Sits at the far end of the title. */
  aside?: ReactNode;
  /** Lies on the tray below the card. */
  foot?: ReactNode;
  children: ReactNode;
}

/** A shallow tray with one raised card in it. */
export function Panel({ kind, title, aside, foot, children }: Props) {
  return (
    <section className={`panel is-${kind}`} aria-label={title}>
      {(title || aside) && (
        <header className="panel-head">
          <h3 className="panel-title">{title}</h3>
          {aside}
        </header>
      )}
      <div className="panel-card">{children}</div>
      {foot}
    </section>
  );
}
