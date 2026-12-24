// Several photos lie in a pile that can be leafed through, or spread out so
// that all edges meet. Every photo keeps its proportions in both.
import {
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { IconButton } from "../ui/IconButton";
import { Glint } from "../ui/Glint";
import { useNear } from "../ui/useNear";
import { useWidth } from "../ui/useWidth";
import { type Arrangement, mosaic, pile, type Place, SHOWN_IN_PILE } from "./arrange";
import { useKept } from "./kept";
import { Lightbox } from "./Lightbox";
import { Part } from "./Part";
import { type Picture, usePictures } from "./pictures";
import type { ComponentOf, Photo } from "./types";

/** Until a photo has arrived. */
const USUAL_RATIO = 4 / 3;
const [NARROWEST, WIDEST] = [0.55, 2.4];
const FAR_ENOUGH = 56;
const STILL = 5;
const MOVE_MS = 240;

export interface Shown extends Photo {
  picture: Picture | null;
}

const ratioOf = ({ picture }: Shown) =>
  Math.min(
    WIDEST,
    Math.max(NARROWEST, picture ? picture.width / picture.height : USUAL_RATIO),
  );

const put = ({ x, y, turn }: Place) => `translate(${x}px, ${y}px) rotate(${turn}deg)`;

/** `from` as seen by a node that already has the size of `to`. */
const putAs = (from: Place, to: Place) =>
  `${put({
    ...from,
    x: from.x + (from.width - to.width) / 2,
    y: from.y + (from.height - to.height) / 2,
  })} scale(${from.width / to.width}, ${from.height / to.height})`;

const isStill = () =>
  typeof matchMedia === "undefined" || matchMedia("(prefers-reduced-motion: reduce)").matches;

interface Drag {
  x: number;
  y: number;
}

/** Lets each photo travel from where it lay to where it lies now. */
function useTravel(places: readonly Place[], width: number) {
  const nodes = useRef(new Map<number, HTMLElement>());
  const before = useRef<{ places: readonly Place[]; width: number }>({ places: [], width: 0 });
  /** Where the top photo was let go. */
  const dropped = useRef<Drag>({ x: 0, y: 0 });
  useLayoutEffect(() => {
    const old = before.current;
    before.current = { places, width };
    const drop = dropped.current;
    dropped.current = { x: 0, y: 0 };
    if (isStill() || old.width !== width) return;
    places.forEach((place, at) => {
      const lay = old.places[at];
      const node = nodes.current.get(at);
      if (!lay || !node?.animate || !place.width) return;
      const isTop = lay.depth === 0;
      const from = isTop ? { ...lay, x: lay.x + drop.x, y: lay.y + drop.y } : lay;
      if (put(from) === put(place) && from.width === place.width) return;
      const frames: Keyframe[] = [{ transform: putAs(from, place) }, { transform: put(place) }];
      // The top one leaves sideways before it slips under the others.
      const isSentBack = isTop && place.depth > 0;
      if (isSentBack) {
        const side = drop.x > 0 ? 1 : -1;
        const aside = { ...from, x: lay.x + lay.width * 0.62 * side, turn: lay.turn + 7 * side };
        const above = places.length + 1;
        frames.splice(0, 1, { ...frames[0], zIndex: above });
        frames.splice(1, 0, { transform: putAs(aside, place), zIndex: above, offset: 0.45 });
      }
      node.animate(frames, {
        duration: isSentBack ? MOVE_MS * 1.5 : MOVE_MS,
        easing: "cubic-bezier(0.32, 0.72, 0, 1)",
      });
    });
  }, [places, width]);
  const nodeAt = (at: number) => (node: HTMLElement | null) => {
    if (node) nodes.current.set(at, node);
    else nodes.current.delete(at);
  };
  return { nodeAt, dropped };
}

/** Pulling the top photo off the pile. */
function useDrag(isOn: boolean, onFlick: (drag: Drag) => void) {
  const start = useRef<Drag | null>(null);
  const wasDragged = useRef(false);
  const offset = (event: PointerEvent<HTMLElement>): Drag => ({
    x: event.clientX - (start.current?.x ?? 0),
    // It follows less up and down: the page scrolls that way.
    y: (event.clientY - (start.current?.y ?? 0)) * 0.3,
  });
  const end = (event: PointerEvent<HTMLElement>, isDropped: boolean) => {
    if (!start.current) return;
    const { x, y } = offset(event);
    start.current = null;
    const node = event.currentTarget;
    node.style.translate = "";
    if (isDropped && Math.abs(x) > FAR_ENOUGH) return onFlick({ x, y });
    if (wasDragged.current && !isStill())
      node.animate?.([{ translate: `${x}px ${y}px` }, { translate: "0 0" }], {
        duration: MOVE_MS,
        easing: "cubic-bezier(0.32, 0.72, 0, 1)",
      });
  };
  return {
    /** A drag ends in a click that nobody meant. */
    wasDragged,
    handlers: isOn && {
      onPointerDown: (event: PointerEvent<HTMLElement>) => {
        if (event.button !== 0) return;
        start.current = { x: event.clientX, y: event.clientY };
        wasDragged.current = false;
      },
      onPointerMove: (event: PointerEvent<HTMLElement>) => {
        if (!start.current) return;
        // Let go where this photo could not hear it.
        if (!(event.buttons & 1)) return end(event, false);
        const { x, y } = offset(event);
        if (!wasDragged.current && Math.abs(x) < STILL) return;
        if (!wasDragged.current) event.currentTarget.setPointerCapture?.(event.pointerId);
        wasDragged.current = true;
        event.currentTarget.style.translate = `${x}px ${y}px`;
      },
      onPointerUp: (event: PointerEvent<HTMLElement>) => end(event, true),
      onPointerCancel: (event: PointerEvent<HTMLElement>) => end(event, false),
    },
  };
}

export function Photos({ id, title, layout, items }: ComponentOf<"photos"> & { id: string }) {
  const { node, isNear } = useNear();
  const loaded = usePictures(isNear ? items.map(({ src }) => src) : []);
  const isReady = isNear && loaded.every((picture) => picture !== null);
  // One that cannot be shown leaves no gap once the others are here.
  const shown = items
    .map((item, at): Shown => ({ ...item, picture: loaded[at] || null }))
    .filter(({ picture }) => picture || !isReady);
  if (!shown.length) return <p className="parts-note">照片無法顯示</p>;
  return (
    <div ref={node}>
      <Album {...{ id, title, layout, shown, isReady }} />
    </div>
  );
}

interface AlbumProps {
  id: string;
  title?: string;
  layout: "stack" | "grid";
  shown: Shown[];
  isReady: boolean;
}

function Album({ id, title, layout, shown, isReady }: AlbumProps) {
  const { box, width } = useWidth();
  const album = useRef<HTMLDivElement>(null);
  const [wantsPile, setPile] = useKept(`${id}/pile`, layout === "stack");
  // Known by name: places change when one of them cannot be shown.
  const [first, setFirst] = useKept<string | null>(`${id}/first`, null);
  const [pointed, setPointed] = useState<number | null>(null);
  const [isOver, setOver] = useState(false);
  const [open, setOpen] = useState<string | null>(null);

  const count = shown.length;
  const isPile = wantsPile && count > 1;
  const top = Math.max(0, shown.findIndex(({ src }) => src === first));
  const opened = shown.findIndex(({ src }) => src === open);
  const bringUp = (at: number) => setFirst(shown[at]?.src ?? null);
  const go = (by: number) => bringUp((top + by + count) % count);
  // They come out once they are here, and a little more under the pointer.
  const spread = !isReady ? 0.15 : isOver ? 1.16 : 1;
  const shapes = shown.map(ratioOf).join();
  const { places, width: taken, height }: Arrangement = useMemo(() => {
    const ratios = shapes.split(",").map(Number);
    if (!isPile) return mosaic(ratios, width);
    const order = ratios.map((_, at) => (top + at) % ratios.length);
    return pile(ratios, order, width, spread);
  }, [shapes, isPile, top, width, spread]);
  const { nodeAt, dropped } = useTravel(places, width);
  const { wasDragged, handlers } = useDrag(isPile && count > 1, (drag) => {
    dropped.current = drag;
    go(1);
  });

  // The keyboard stays with the photo on top.
  useEffect(() => {
    const photos = album.current?.querySelectorAll<HTMLElement>(".photo");
    if (isPile && photos && [...photos].includes(document.activeElement as HTMLElement)) {
      photos[top]?.focus({ preventScroll: true });
    }
  }, [isPile, top]);

  // And after a large one, with the photo that was seen last.
  const seen = useRef<string | null>(null);
  useEffect(() => {
    const at = shown.findIndex(({ src }) => src === seen.current);
    if (open === null && at >= 0) {
      album.current?.querySelectorAll<HTMLElement>(".photo")[at]?.focus({ preventScroll: true });
    }
    seen.current = open;
  }, [open, shown]);

  const press = (event: MouseEvent, at: number) => {
    // A press of a key counts no clicks, so it is never the end of a drag.
    if (wasDragged.current && event.detail > 0) return;
    if (isPile && at !== top) bringUp(at);
    else if (shown[at]?.picture) setOpen(shown[at].src);
  };
  const turn = (event: KeyboardEvent) => {
    const by = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    if (!by || !isPile) return;
    event.preventDefault();
    go(by);
  };
  const named = isPile ? top : pointed;
  const caption = named === null ? undefined : shown[named]?.caption;

  return (
    <Part kind="photos" title={title}>
      <div ref={box} />
      <div
        ref={album}
        className={isPile ? "photos is-pile" : "photos"}
        style={{ width: taken, height }}
        onKeyDown={turn}
        onPointerDownCapture={() => {
          wasDragged.current = false;
        }}
        onPointerEnter={() => setOver(true)}
        onPointerLeave={() => {
          setOver(false);
          setPointed(null);
        }}
      >
        {shown.map((photo, at) => {
          const place = places[at] as Place;
          const isTop = isPile && at === top;
          return (
            <button
              key={photo.src}
              ref={nodeAt(at)}
              type="button"
              className={place.depth < SHOWN_IN_PILE ? "photo" : "photo is-under"}
              aria-label={photo.caption ?? `第 ${at + 1} 張照片`}
              tabIndex={isPile && !isTop ? -1 : 0}
              style={{
                width: place.width,
                height: place.height,
                transform: put(place),
                zIndex: isPile ? count - place.depth : undefined,
              }}
              onClick={(event) => press(event, at)}
              onPointerEnter={() => setPointed(at)}
              onFocus={() => setPointed(at)}
              {...(isTop && handlers)}
            >
              {photo.picture ? (
                <img src={photo.picture.url} alt="" draggable={false} />
              ) : (
                <Glint />
              )}
            </button>
          );
        })}
      </div>
      <div className="photos-foot" style={{ maxWidth: taken }}>
        <p className="photos-caption">{caption ?? (count > 1 && !isPile ? `${count} 張照片` : "")}</p>
        {isPile && <span className="part-aside">{`${top + 1} / ${count}`}</span>}
        {isPile && (
          <>
            <IconButton icon="back" label="上一張" onClick={() => go(-1)} />
            <IconButton icon="next" label="下一張" onClick={() => go(1)} />
          </>
        )}
        {count > 1 && (
          <IconButton
            icon={isPile ? "grid" : "stack"}
            label={isPile ? "攤開照片" : "疊起照片"}
            onClick={() => setPile(!isPile)}
          />
        )}
      </div>
      {opened >= 0 && (
        <Lightbox
          photos={shown}
          at={opened}
          onMove={(at) => {
            setOpen(shown[at]?.src ?? null);
            if (isPile) bringUp(at);
          }}
          onClose={() => setOpen(null)}
        />
      )}
    </Part>
  );
}
