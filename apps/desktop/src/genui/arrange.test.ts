import { describe, expect, it } from "vitest";
import { mosaic, pile, type Place, SHOWN_IN_PILE } from "./arrange";

const RATIOS = [0.75, 0.7, 1, 1.26, 1.5, 1.33];
const right = ({ x, width }: Place) => x + width;
const bottom = ({ y, height }: Place) => y + height;

/** Half the width that a photo takes when it is turned. */
const reach = ({ width, height, turn }: Place) => {
  const lean = (Math.abs(turn) * Math.PI) / 180;
  return (width * Math.cos(lean) + height * Math.sin(lean)) / 2;
};

describe("spreading photos out", () => {
  it.each([1, 2, 3, 4, 5, 6, 12, 24])("keeps %i of them apart and inside", (count) => {
    const ratios = Array.from({ length: count }, (_, at) => RATIOS[at % RATIOS.length] ?? 1);
    for (const width of [300, 520, 704]) {
      const { places, height } = mosaic(ratios, width);
      expect(places).toHaveLength(count);
      places.forEach((place, at) => {
        expect(place.width / place.height).toBeCloseTo(ratios[at] ?? 0, 3);
        expect(place.x).toBeGreaterThan(-0.01);
        expect(right(place)).toBeLessThan(width + 0.01);
        expect(bottom(place)).toBeLessThan(height + 0.01);
        for (const other of places.slice(0, at)) {
          const isApart =
            right(other) <= place.x || right(place) <= other.x || bottom(other) <= place.y || bottom(place) <= other.y;
          expect(isApart).toBe(true);
        }
      });
    }
  });

  it.each([[[0.75]], [[0.55, 0.55]]])("starts at the left edge when too narrow for the row", (ratios) => {
    expect(mosaic(ratios, 704).places[0]?.x).toBe(0);
  });

  it("puts a wide one beside two smaller ones, all edges flush", () => {
    const { places, height } = mosaic([1.5, 1.4, 1.3], 704);
    const [large, upper, lower] = places as [Place, Place, Place];
    expect(large.height).toBeCloseTo(height, 3);
    expect(right(upper)).toBeCloseTo(704, 3);
    expect(right(lower)).toBeCloseTo(704, 3);
    expect(bottom(lower)).toBeCloseTo(height, 3);
  });
});

describe("piling photos up", () => {
  it.each([280, 380, 704])("stays inside a box %i wide", (width) => {
    const { places, width: taken, height } = pile([2, 3, 4, 5, 0, 1], width, 1.16);
    expect(taken).toBeLessThanOrEqual(width);
    for (const place of places) {
      const middle = place.x + place.width / 2;
      expect(middle - reach(place)).toBeGreaterThanOrEqual(0);
      expect(middle + reach(place)).toBeLessThanOrEqual(taken);
      expect(bottom(place)).toBeLessThan(height);
      expect(place.width).toBe(place.height);
    }
    expect(places.map(({ depth }) => depth)).toEqual([4, 5, 0, 1, 2, 3]);
  });

  it("shows the edge of each one below at the right, and none at the left", () => {
    for (const first of [0, 1, 2, 3, 4, 5]) {
      const order = RATIOS.map((_, at) => (first + at) % RATIOS.length);
      const { places } = pile(order, 704);
      const deck = order.slice(0, SHOWN_IN_PILE).map((at) => places[at] as Place);
      deck.slice(1).forEach((place, at) => {
        expect(right(place)).toBeGreaterThan(right(deck[at] as Place) + 12);
        expect(place.x).toBeGreaterThan((deck[0] as Place).x);
      });
    }
  });
});
