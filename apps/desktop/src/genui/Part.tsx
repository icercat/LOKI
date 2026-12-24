import type { ReactNode } from "react";

interface Props {
  kind: string;
  title?: string;
  /** Sits at the far end of the title. */
  aside?: ReactNode;
  children: ReactNode;
}

/** Something Loki lays out in a reply. It lies on the page like the words
    around it, on the same left edge, with nothing drawn around it. */
export function Part({ kind, title, aside, children }: Props) {
  return (
    <section className={`part is-${kind}`} aria-label={title}>
      {(title || aside) && (
        <header className="part-head">
          <h3 className="part-title">{title}</h3>
          {aside}
        </header>
      )}
      {children}
    </section>
  );
}
