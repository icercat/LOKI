import type { ReactNode } from "react";

interface Props {
  kind: string;
  /** Printed on the part above the perforation. */
  title?: string;
  /** Sits at the far end of the title. */
  aside?: ReactNode;
  children: ReactNode;
}

/** A piece of card stock: notched where it is perforated. */
export function Ticket({ kind, title, aside, children }: Props) {
  return (
    <section className={`ticket is-${kind}`} aria-label={title}>
      {(title || aside) && (
        <header className="ticket-part ticket-head">
          <h3 className="ticket-title">{title}</h3>
          {aside}
        </header>
      )}
      <div className="ticket-part">{children}</div>
    </section>
  );
}
