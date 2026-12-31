/**
 * The queue's tracks as the library has them now. An entry keeps the row of
 * the moment it was queued; the panel draws these over it, so a rating or a
 * key changed since shows there too.
 */
import { useEffect, useMemo, useRef, useState } from "react";

import { getBackend } from "@/ipc/client";
import type { RowDto } from "@/ipc/types";
import type { QueueEntry } from "@/lib/playQueue";

const NONE: ReadonlyMap<string, RowDto> = new Map();

/** A device's or a folder's file has no numeric id and is not in the collection. */
export const inCollection = (trackId: string) => /^\d+$/.test(trackId);

/**
 * The current rows by track id. A track that is not in the library, or whose
 * row has not been read yet, is not in it: that one keeps its snapshot.
 *
 * Asked again when the library, the set of tracks or `extraColumns` changes,
 * not when the queue only changes its order.
 *
 * `pending` lies over the rows, and stays there until the next answer: the
 * shell drops an edit when the library has it, which is before these do.
 */
export function useQueueRows(
  entries: readonly QueueEntry[], extraColumns: readonly string[], libraryGeneration: number,
  pending: ReadonlyMap<string, Partial<RowDto>>,
): ReadonlyMap<string, RowDto> {
  const [rows, setRows] = useState(NONE);
  const latest = useRef(pending);
  const held = useRef(new Map<string, Partial<RowDto>>());
  useEffect(() => {
    latest.current = pending;
    for (const [id, edit] of pending) held.current.set(id, { ...held.current.get(id), ...edit });
  }, [pending]);
  const asked = useMemo(() => JSON.stringify([
    [...new Set(entries.map((entry) => entry.row.id).filter(inCollection))].sort(), extraColumns,
  ]), [entries, extraColumns]);

  useEffect(() => {
    const [ids, extra] = JSON.parse(asked) as [string[], string[]];
    if (ids.length === 0) return;
    let live = true;
    let asks = 0;
    let answered = false;
    let stop = () => {};
    void getBackend().then(async (backend) => {
      if (!live) return;
      const read = async () => {
        const mine = ++asks;
        try {
          const found = await backend.trackRows(ids, extra);
          if (!live || mine !== asks) return;
          answered = true;
          held.current = new Map(latest.current);
          setRows(new Map(found.flatMap((row) => (row ? [[row.id, row] as const] : []))));
        } catch {
          // The library is still loading, or cannot be read: the snapshots stand.
        }
      };
      const stopReady = backend.onLibraryReady(() => void read());
      // A cue edit changes one track and brings no new generation.
      const stopCues = backend.onCuesChanged((track) => { if (ids.includes(track)) void read(); });
      stop = () => { stopReady(); stopCues(); };
      await read();
      // The library can become ready before the listener for it is registered.
      await stopReady.ready;
      if (live && !answered) await read();
    }).catch(() => {});
    return () => {
      live = false;
      stop();
    };
  }, [asked, libraryGeneration]);

  return useMemo(() => new Map([...rows].map(([id, row]) =>
    [id, { ...row, ...held.current.get(id), ...pending.get(id) }])), [rows, pending]);
}
