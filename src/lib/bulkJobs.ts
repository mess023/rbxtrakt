import type { ImportReport, RemovedFiles } from "@/ipc/types";
import { slices } from "./jobQueue";

/**
 * The slice loops behind the status bar's long library jobs (#291): import
 * files, remove tracks from the collection. Each slice is one backend call
 * and one database transaction, so a Stop lands between slices and the
 * library holds every slice before it, whole, and nothing of the ones after.
 * Kept apart from `App` so that is testable without a component.
 */

/** Files per import call, tracks per removal call. */
export const IMPORT_SLICE = 100;
export const REMOVE_SLICE = 100;

/** What an import came to, over every slice it reached. */
export interface SlicedImport {
  /** Files sent to the backend, which is all of them unless it was stopped. */
  reached: number;
  imported: number;
  /** Each file left out, as "file name: reason". */
  skipped: string[];
  existing: number;
  /** The tracks that were added, for Auto Analysis. */
  tracks: ImportReport["tracks"];
  /** Every track the files stand for, added or already held, in file order. */
  ids: string[];
}

/**
 * Imports `files` a slice at a time, stopping between slices once `signal`
 * is aborted. `progress` hears how many files have been sent after each
 * slice. A slice that fails throws; the slices before it stay imported.
 */
export async function importInSlices(
  files: readonly string[],
  importSlice: (paths: string[]) => Promise<ImportReport>,
  signal: AbortSignal,
  progress: (reached: number, sofar: SlicedImport) => void = () => undefined,
  size = IMPORT_SLICE,
): Promise<SlicedImport> {
  const done: SlicedImport = { reached: 0, imported: 0, skipped: [], existing: 0, tracks: [], ids: [] };
  for (const slice of slices(files, size)) {
    if (signal.aborted) break;
    const result = await importSlice(slice);
    done.reached += slice.length;
    done.imported += result.imported;
    done.skipped.push(...result.skipped);
    done.existing += result.existing.length;
    done.tracks.push(...result.tracks);
    // Files the library already held still stand for their tracks.
    for (const track of [...result.tracks, ...result.existing]) done.ids.push(track.id);
    progress(done.reached, done);
  }
  return done;
}

/**
 * Removes `tracks` from the collection a slice at a time, stopping between
 * slices once `signal` is aborted, and answers how many were removed. A
 * track is its id, or whatever else `removeSlice` takes one as. `progress`
 * hears the running count after each slice. A slice that fails throws; the
 * slices before it stay removed.
 */
export async function removeInSlices<T>(
  tracks: readonly T[],
  removeSlice: (tracks: T[]) => Promise<unknown>,
  signal: AbortSignal,
  progress: (removed: number) => void = () => undefined,
  size = REMOVE_SLICE,
): Promise<number> {
  let removed = 0;
  for (const slice of slices(tracks, size)) {
    if (signal.aborted) break;
    await removeSlice(slice);
    removed += slice.length;
    progress(removed);
  }
  return removed;
}

/** What Remove from Collection and Delete File came to, over every slice it reached. */
export type RemovedFilesSofar = Omit<RemovedFiles, "generation">;

/** Adds one slice's tracks and files to the running totals. */
export function addRemovedFiles(sofar: RemovedFilesSofar, slice: RemovedFiles): void {
  sofar.removed += slice.removed;
  sofar.extra.push(...slice.extra);
  sofar.deleted.push(...slice.deleted);
  sofar.failed.push(...slice.failed);
}

/**
 * The question Remove from Collection and Delete File asks first. `sharing`
 * is how many tracks beyond the `count` selected ones use one of their files
 * and go with them, or `null` when that could not be counted.
 *
 * It is drawn in the page, like the status line of `removedFilesReport`.
 */
export function removalQuestion(count: number, sharing: number | null): string {
  const one = count === 1;
  const others = sharing === null
    ? " Other tracks in the collection that use the same file are removed too."
    : sharing < 1
      ? ""
      : sharing === 1
        ? " 1 other track in the collection uses the same file and is removed too."
        : ` ${sharing} other tracks in the collection use the same file and are removed too.`;
  const what = one
    ? "Remove 1 track from the collection and delete its file from the disk? The track leaves the collection and every playlist. The file is deleted for good and does not go to the Recycle Bin or Trash."
    : `Remove ${count} tracks from the collection and delete their files from the disk? The tracks leave the collection and every playlist. The files are deleted for good and do not go to the Recycle Bin or Trash.`;
  return `${what} This can’t be undone.${others}`;
}

/**
 * What Remove from Collection and Delete File says when it is over: the status
 * line, and for a message box every file left on the disk with why, or
 * `null` when there is none. `selected` is every track that was asked
 * for, sent or not: a track a slice took along because it used another's
 * file is only "not selected" when it is not one of those. `stopped` is a
 * Stop that left selected tracks unsent.
 *
 * The status line is drawn in the page, where the catalogs' templates are
 * matched against any text (`src/i18n/index.tsx`): it must not end as one
 * of them does, "track." among them.
 */
export function removedFilesReport(
  files: RemovedFilesSofar,
  selected: readonly string[],
  stopped: boolean,
): { status: string; details: string | null } {
  const tracks = `${files.removed} track${files.removed === 1 ? "" : "s"}`;
  const deleted = `${files.deleted.length} file${files.deleted.length === 1 ? "" : "s"}`;
  const asked = new Set(selected);
  const extra = files.extra.filter((id) => !asked.has(id)).length;
  const others = extra < 1
    ? ""
    : extra === 1
      ? " 1 was not selected: it used the same file as a selected one."
      : ` ${extra} were not selected: they used the same file as a selected one.`;
  const done = `${stopped ? "Stopped: removed" : "Removed"} ${tracks} from the collection and deleted ${deleted}.${others}`;
  const kept = files.failed.map(({ path, reason }) => `${path}: ${reason}`);
  if (kept.length === 0) return { status: done, details: null };
  const left = kept.length === 1 ? "1 file was not deleted" : `${kept.length} files were not deleted`;
  return { status: `${done} ${left}.`, details: [done, `${left}:`, ...kept].join("\n") };
}
