const GLIDE = { duration: 220, easing: "cubic-bezier(0.16, 1, 0.3, 1)" };
const NEAR_PX = 1;

const prefersStill = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

/** The row an element lies in, piece by piece, and the rows around it. */
export function around(element: Element | null): Element[] {
  const row = element?.closest("li");
  if (!row) return [];
  const others = [...(row.parentElement?.children ?? [])].filter((other) => other !== row);
  return [...others, ...row.children];
}

/** Lets things glide to where a change of the page puts them. `change` must
 *  have changed the page when it returns. */
export function smoothly(things: readonly Element[], change: () => void): void {
  const before = things.map((thing) => thing.getBoundingClientRect().top);
  change();
  if (prefersStill()) return;
  const moved = things.map((thing, at) => (before[at] ?? 0) - thing.getBoundingClientRect().top);
  things.forEach((thing, at) => {
    const by = moved[at] ?? 0;
    if (Math.abs(by) <= NEAR_PX) return;
    thing.animate?.([{ transform: `translateY(${by}px)` }, { transform: "none" }], GLIDE);
  });
}
