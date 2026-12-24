// Where each photo lies. Both arrangements keep a photo's own proportions, so
// that one can turn into the other by moving, turning and scaling alone.

export interface Place {
  x: number;
  y: number;
  width: number;
  height: number;
  turn: number;
  /** 0 lies on top. */
  depth: number;
}

export interface Arrangement {
  places: Place[];
  /** As much of the given width as they take. */
  width: number;
  height: number;
}

const GAP = 6;
const PILE_HEIGHT = 292;
const PILE_WIDEST = 340;
/** Above and below, where a leaning corner and the shadow go. */
const PILE_MARGIN = 14;
/** The white margin of a print, which stands where the words start. */
const PILE_EDGE = 5;
const ROW_HEIGHT = 180;
const MAX_ROW = 330;

/** How far each one below the top looks out at the right. A little uneven, like
    prints pushed aside by hand. */
const DECK = [
  { out: 0, turn: 0, scale: 1 },
  { out: 38, turn: 2.2, scale: 0.94 },
  { out: 68, turn: 3.4, scale: 0.87 },
  { out: 93, turn: 5.4, scale: 0.81 },
  { out: 112, turn: 6.6, scale: 0.75 },
] as const;
export const SHOWN_IN_PILE = DECK.length;
/** What the last one needs at the right, leaning and with its margin. */
const PILE_OUT = 146;

/** A deck that goes off to the right: the next one comes in from there. `order`
    lists the photos from the top down; `spread` pulls them further out. */
export function pile(
  ratios: readonly number[],
  order: readonly number[],
  width: number,
  spread = 1,
): Arrangement {
  const widest = Math.min(PILE_WIDEST, width - PILE_EDGE - PILE_OUT);
  const tallOf = (ratio: number) => Math.min(PILE_HEIGHT, widest / ratio);
  const wideOf = (ratio: number) => tallOf(ratio) * ratio;
  const front = wideOf(ratios[order[0] ?? 0] ?? 1);
  const places: Place[] = ratios.map(() => ({ x: 0, y: 0, width: 0, height: 0, turn: 0, depth: 0 }));
  order.forEach((photo, depth) => {
    const ratio = ratios[photo] ?? 1;
    const { out, turn, scale } = DECK[Math.min(depth, DECK.length - 1)] as (typeof DECK)[number];
    const edge = front + out * spread;
    // Never so wide that it would look out at the left as well.
    const wide = depth ? Math.min(wideOf(ratio) * scale, edge - out * 0.3) : front;
    const tall = wide / ratio;
    places[photo] = {
      x: PILE_EDGE + edge - wide,
      y: PILE_MARGIN + (PILE_HEIGHT - tall) / 2,
      width: wide,
      height: tall,
      turn: turn * spread,
      depth,
    };
  });
  // The same whichever lies on top, so that nothing beside it moves.
  const taken = PILE_EDGE + Math.max(...ratios.map(wideOf)) + PILE_OUT;
  return { places, width: taken, height: PILE_HEIGHT + PILE_MARGIN * 2 };
}

interface Tile {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** One large, two beside it, all edges flush. */
function hero([large = 1, upper = 1, lower = 1]: readonly number[], width: number): Tile[] {
  const share = 1 / (1 / upper + 1 / lower);
  const height = (width - GAP + share * GAP) / (large + share);
  const side = share * (height - GAP);
  const left = height * large;
  return [
    { x: 0, y: 0, width: left, height },
    { x: left + GAP, y: 0, width: side, height: side / upper },
    { x: left + GAP, y: side / upper + GAP, width: side, height: side / lower },
  ];
}

function row(ratios: readonly number[], width: number): Tile[] {
  const sum = ratios.reduce((total, ratio) => total + ratio, 0);
  const flush = (width - GAP * (ratios.length - 1)) / sum;
  const height = Math.min(flush, MAX_ROW);
  // Too tall to reach both edges, so it stands in the middle.
  let x = (width - height * sum - GAP * (ratios.length - 1)) / 2;
  return ratios.map((ratio) => {
    const tile = { x, y: 0, width: ratio * height, height };
    x += tile.width + GAP;
    return tile;
  });
}

/** Cuts what is left into rows of about the same height. */
function rowsOf(ratios: readonly number[], width: number): number[][] {
  const total = ratios.reduce((sum, ratio) => sum + ratio, 0);
  const count = Math.max(1, Math.min(ratios.length, Math.round((total * ROW_HEIGHT) / width)));
  const rows: number[][] = Array.from({ length: count }, () => []);
  let passed = 0;
  for (const ratio of ratios) {
    const at = Math.min(count - 1, Math.floor(((passed + ratio / 2) / total) * count));
    rows[at]?.push(ratio);
    passed += ratio;
  }
  return rows.filter((each) => each.length > 0);
}

export function mosaic(ratios: readonly number[], width: number): Arrangement {
  const blocks: Tile[][] = [];
  let rest = ratios;
  if (ratios.length === 3 || ratios.length > 4) {
    const block = hero(ratios.slice(0, 3), width);
    if ((block[0]?.height ?? 0) <= MAX_ROW * 1.2) {
      blocks.push(block);
      rest = ratios.slice(3);
    }
  }
  if (rest.length) blocks.push(...rowsOf(rest, width).map((each) => row(each, width)));

  let top = 0;
  const places: Place[] = [];
  for (const block of blocks) {
    const height = Math.max(...block.map((tile) => tile.y + tile.height));
    for (const tile of block) places.push({ ...tile, y: tile.y + top, turn: 0, depth: 0 });
    top += height + GAP;
  }
  return { places, width, height: Math.max(0, top - GAP) };
}
