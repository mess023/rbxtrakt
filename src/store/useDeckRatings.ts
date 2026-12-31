/**
 * The ratings of the tracks on the decks, as they are now.
 *
 * A deck keeps the row it was loaded with, and that row can come from the
 * queue, which keeps rows for days. Its rating is read when it is loaded and
 * after every change to the library, so a rating from the track list, an Undo
 * or the deck itself shows on the deck.
 */
import { useCallback, useEffect, useRef, useState } from "react";

import { getBackend } from "@/ipc/client";

export function useDeckRatings(a: string | null, b: string | null) {
  const [ratings, setRatings] = useState<ReadonlyMap<string, number>>(new Map());
  const latest = useRef(0);
  const read = useCallback(async () => {
    // Loose files and a stick's tracks have no numeric id, and no rating here.
    const ids = [a, b].filter((id): id is string => id !== null && /^\d+$/.test(id));
    const request = ++latest.current;
    if (ids.length === 0) return;
    try {
      const found = await (await getBackend()).trackRatings(ids);
      if (request !== latest.current) return;
      setRatings(new Map(ids.flatMap((id, at) => {
        const rating = found[at];
        return rating === null || rating === undefined ? [] : [[id, rating] as const];
      })));
    } catch {
      // The deck goes on showing the rating its row was loaded with.
    }
  }, [a, b]);

  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    void read();
    void getBackend().then((backend) => {
      const off = backend.onLibraryChanged(() => { void read(); });
      if (live) stop = off;
      else off();
    });
    return () => {
      live = false;
      stop?.();
    };
  }, [read]);

  /** Shows a rating at once, before the library has been read again. */
  const show = useCallback((ids: readonly string[], stars: number) => {
    // An answer on its way is from before this rating.
    latest.current++;
    setRatings((now) => new Map([...now, ...ids.map((id) => [id, stars] as const)]));
  }, []);

  return { ratings, show, read };
}
