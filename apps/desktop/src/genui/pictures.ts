import { createContext, useContext, useEffect, useState } from "react";

export interface Picture {
  url: string;
  width: number;
  height: number;
}

/** Asks the host for a picture that a tool named in this reply. */
export type Fetch = (src: string, isLarge: boolean) => Promise<Picture>;

export const PictureSource = createContext<Fetch>(() =>
  Promise.reject(new Error("no pictures here")),
);

/** `null` while it is on its way, `false` when it cannot be shown. */
export type Loaded = Picture | null | false;

export function usePictures(sources: readonly string[], isLarge = false): Loaded[] {
  const fetch = useContext(PictureSource);
  const [loaded, setLoaded] = useState<ReadonlyMap<string, Picture | false>>(new Map());
  const key = JSON.stringify(sources);
  useEffect(() => {
    let isGone = false;
    const settle = (src: string, picture: Picture | false) => {
      if (!isGone) setLoaded((known) => new Map(known).set(src, picture));
    };
    for (const src of JSON.parse(key) as string[]) {
      fetch(src, isLarge).then(
        (picture) => settle(src, picture),
        () => settle(src, false),
      );
    }
    return () => {
      isGone = true;
    };
  }, [fetch, key, isLarge]);
  return sources.map((src) => loaded.get(src) ?? (loaded.has(src) ? false : null));
}
