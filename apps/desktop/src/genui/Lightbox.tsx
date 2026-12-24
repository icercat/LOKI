import type { KeyboardEvent } from "react";
import { Dialog } from "../ui/Dialog";
import { IconButton } from "../ui/IconButton";
import { usePictures } from "./pictures";
import type { Shown } from "./Photos";

interface Props {
  photos: Shown[];
  at: number;
  onMove(at: number): void;
  onClose(): void;
}

const STEP: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1 };

/** One photo as large as the window allows, with the others at hand below. */
export function Lightbox({ photos, at, onMove, onClose }: Props) {
  const photo = photos[at];
  const [large] = usePictures(photo ? [photo.src] : [], true);
  if (!photo) return null;
  const picture = large || photo.picture;
  const go = (by: number) => onMove((at + by + photos.length) % photos.length);
  const turn = (event: KeyboardEvent) => {
    const by = STEP[event.key];
    if (!by || photos.length < 2) return;
    event.preventDefault();
    go(by);
  };
  return (
    <Dialog className="lightbox" label={photo.caption ?? "照片"} onClose={onClose}>
      <div className="lightbox-body" onKeyDown={turn}>
        <div className="lightbox-head">
          <p>{photo.caption}</p>
          {photos.length > 1 && <span className="panel-aside">{`${at + 1} / ${photos.length}`}</span>}
          <IconButton icon="close" label="關閉" onClick={onClose} />
        </div>
        {picture && (
          <img
            key={photo.src}
            className="lightbox-photo"
            src={picture.url}
            alt={photo.caption ?? `第 ${at + 1} 張照片`}
            style={{ aspectRatio: `${picture.width} / ${picture.height}` }}
          />
        )}
        {photos.length > 1 && (
          <div className="lightbox-strip">
            {photos.map(({ src, caption, picture: small }, place) => (
              <button
                key={src}
                type="button"
                aria-label={caption ?? `第 ${place + 1} 張照片`}
                aria-current={place === at}
                onClick={() => onMove(place)}
              >
                {small && <img src={small.url} alt="" />}
              </button>
            ))}
          </div>
        )}
      </div>
    </Dialog>
  );
}
