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
  height: number;
}

const GAP = 6;
const PILE_HEIGHT = 286;
const PILE_MARGIN = 26;
/** The white margin of a print and a little more. */
const PILE_EDGE = 8;
const ROW_HEIGHT = 180;
const MAX_ROW = 330;

/** How each one below the top peeks out. Uneven, like photos put down by hand. */
const FAN = [
  { x: 0, y: 0, turn: -1.2, scale: 1 },
  { x: 0.3, y: 6, turn: 5, scale: 0.92 },
  { x: -0.31, y: 9, turn: -6.5, scale: 0.9 },
  { x: 0.52, y: 20, turn: 10, scale: 0.8 },
  { x: -0.53, y: 22, turn: -11, scale: 0.78 },
];
export const SHOWN_IN_PILE = FAN.length;

/** `order` lists the photos from the top down; `spread` opens the fan further. */
export function pile(
  ratios: readonly number[],
  order: readonly number[],
  width: number,
  spread = 1,
): Arrangement {
  const most = Math.min(width * 0.62, 400);
  const places: Place[] = ratios.map(() => ({ x: 0, y: 0, width: 0, height: 0, turn: 0, depth: 0 }));
  const middle = PILE_MARGIN + PILE_HEIGHT / 2;
  // The fan opens as far as there is room at the sides.
  const reach = Math.min(width * 0.46, 330) * spread;
  order.forEach((photo, depth) => {
    const ratio = ratios[photo] ?? 1;
    const { x, y, turn, scale } = FAN[Math.min(depth, FAN.length - 1)] as (typeof FAN)[number];
    const tall = Math.min(PILE_HEIGHT, most / ratio) * scale;
    const wide = tall * ratio;
    // Turned, it takes more room; in a narrow window it moves in.
    const lean = (Math.abs(turn * spread) * Math.PI) / 180;
    const half = (wide * Math.cos(lean) + tall * Math.sin(lean)) / 2 + PILE_EDGE;
    const centre = Math.min(Math.max(width / 2 + x * reach, half), Math.max(half, width - half));
    places[photo] = {
      x: centre - wide / 2,
      y: middle + y - tall / 2,
      width: wide,
      height: tall,
      turn: turn * spread,
      depth,
    };
  });
  return { places, height: PILE_HEIGHT + PILE_MARGIN * 2 };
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
  return { places, height: Math.max(0, top - GAP) };
}
