import type { AllDuplicateGroup, AllDuplicateTrack, DuplicateRemoval, DuplicatesDeletePreview, RemovedDuplicates } from "@/ipc/types";
import type { RemovedFilesSofar } from "./bulkJobs";

/**
 * What the All Duplicates screen works out for itself. The backend finds the
 * groups and orders each one best first; nothing here re-sorts them. Kept
 * apart from the component so the rules are testable without one.
 */

/** A group's identity from one read to the next: its track ids, in order. */
export const groupKey = (group: AllDuplicateGroup): string => group.tracks.map((track) => track.id).join(",");

/** `select all lowest quality`: every track of every group except its first, the best. */
export function allButBest(groups: readonly AllDuplicateGroup[]): Set<string> {
  const ticked = new Set<string>();
  for (const group of groups) {
    for (const track of group.tracks.slice(1)) ticked.add(track.id);
  }
  return ticked;
}

/**
 * The ticks that survive a re-read: a track that is still listed, in a group
 * whose best copy is the one it had in `before`, the list the tick was made
 * on. A re-read can rank a group anew, and a tick that meant "not the best"
 * must not end up on the copy that is the best now. Answers `ticked` itself
 * when nothing fell away, so a re-read that changed nothing re-renders
 * nothing.
 */
export function keepListed(
  ticked: ReadonlySet<string>,
  groups: readonly AllDuplicateGroup[],
  before: readonly AllDuplicateGroup[],
): ReadonlySet<string> {
  if (ticked.size === 0) return ticked;
  // Each track's best copy as it was listed when the tick was made.
  const was = new Map<string, string>();
  for (const group of before) {
    const best = group.tracks[0]?.id;
    if (best !== undefined) for (const track of group.tracks) was.set(track.id, best);
  }
  const kept = new Set<string>();
  for (const group of groups) {
    const best = group.tracks[0]?.id;
    for (const track of group.tracks) if (ticked.has(track.id) && was.get(track.id) === best) kept.add(track.id);
  }
  return kept.size === ticked.size ? ticked : kept;
}

/**
 * What a delete sends: every ticked track, with the copy of its group that
 * takes over its playlists and cues. That is the first unticked one, the
 * best one left, or `null` when the whole group is ticked.
 */
export function removalsOf(groups: readonly AllDuplicateGroup[], ticked: ReadonlySet<string>): DuplicateRemoval[] {
  return groups.flatMap((group) => {
    const keep = group.tracks.find((track) => !ticked.has(track.id))?.id ?? null;
    return group.tracks.filter((track) => ticked.has(track.id)).map((track) => ({ track: track.id, keep }));
  });
}

/**
 * Whether a group can hold exact copies at all: two or more of its files are
 * on the disk with the same size. Only such a group is worth reading byte
 * for byte.
 */
export function needsByteComparison(group: AllDuplicateGroup): boolean {
  const sizes = new Set<number>();
  for (const track of group.tracks) {
    if (!track.present) continue;
    if (sizes.has(track.sizeBytes)) return true;
    sizes.add(track.sizeBytes);
  }
  return false;
}

/** How many of the listed tracks are ticked, and their size as the library records it. */
export function tickedTotals(
  groups: readonly AllDuplicateGroup[],
  ticked: ReadonlySet<string>,
): { tracks: number; bytes: number } {
  let tracks = 0;
  let bytes = 0;
  for (const group of groups) {
    for (const track of group.tracks) {
      if (!ticked.has(track.id)) continue;
      tracks += 1;
      bytes += track.sizeBytes;
    }
  }
  return { tracks, bytes };
}

const MB = 1024 ** 2;

/**
 * `1.8 GB` / `512 MB` / `0.4 MB`: binary units, 1 GB being 1024^3 bytes. GB
 * with one decimal from 1 GB up, whole MB below it, and one decimal below
 * 10 MB. The switches sit where the rounded number changes, so a size never
 * reads `1024 MB` or `10.0 MB`.
 */
export function formatSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "";
  const mb = bytes / MB;
  if (mb >= 1023.5) return `${(mb / 1024).toFixed(1)} GB`;
  if (mb >= 9.95) return `${Math.round(mb)} MB`;
  return `${mb.toFixed(1)} MB`;
}

/**
 * `24-bit / 96 kHz` for a lossless file, the parts the library does not know
 * left out; `320 kbps` for a lossy one, or nothing when that is unknown.
 */
export function qualityOf(track: Pick<AllDuplicateTrack, "lossless" | "bitDepth" | "sampleRate" | "bitrate">): string {
  if (!track.lossless) return track.bitrate > 0 ? `${track.bitrate} kbps` : "";
  const parts: string[] = [];
  if (track.bitDepth > 0) parts.push(`${track.bitDepth}-bit`);
  if (track.sampleRate > 0) parts.push(`${Number((track.sampleRate / 1000).toFixed(1))} kHz`);
  return parts.join(" / ");
}

type Translate = (text: string, values?: Readonly<Record<string, string | number>>) => string;

/**
 * The one question DELETE SELECTED PERMANENTLY asks: how many tracks go and
 * how much disk space their files take, then what that means, what becomes
 * of the playlists and cues, and how many files stay because another track
 * still uses them. `preview` is the backend's count, so a file that stays is
 * not in the size; `removals` is what the delete will send.
 */
export function deleteQuestion(preview: DuplicatesDeletePreview, removals: readonly DuplicateRemoval[], t: Translate): string {
  const size = formatSize(preview.bytes);
  const one = preview.tracks === 1;
  const said = [
    one
      ? t("Delete 1 track permanently ({size})?", { size })
      : t("Delete {count} tracks permanently ({size})?", { count: preview.tracks, size }),
    one
      ? t("The track leaves the collection and every playlist. Its file is deleted from the disk for good and does not go to the Recycle Bin or Trash. This can’t be undone.")
      : t("The tracks leave the collection and every playlist. Their files are deleted from the disk for good and do not go to the Recycle Bin or Trash. This can’t be undone."),
  ];
  if (removals.some((removal) => removal.keep !== null)) {
    said.push(t("Playlists and cues move to the copy that stays, where it has room for them."));
  }
  if (removals.some((removal) => removal.keep === null)) {
    said.push(t("Where every copy in a group is ticked, no copy stays and its playlists and cues are lost."));
  }
  if (preview.kept === 1) {
    said.push(t("1 file stays on the disk because another track in the collection still uses it. It is not counted in the size."));
  } else if (preview.kept > 1) {
    said.push(t("{count} files stay on the disk because another track in the collection still uses them. They are not counted in the size.", { count: preview.kept }));
  }
  return said.join(" ");
}

/** What a delete came to, over every slice it reached. */
export type RemovedDuplicatesSofar = Omit<RemovedDuplicates, "generation">;

/** Adds one slice's tracks and files to the running totals. */
export function addRemovedDuplicates(sofar: RemovedDuplicatesSofar, slice: RemovedDuplicates): void {
  sofar.removed += slice.removed;
  sofar.deleted.push(...slice.deleted);
  sofar.kept.push(...slice.kept);
  sofar.failed.push(...slice.failed);
}

/**
 * The totals in the shape `removedFilesReport` says: a kept file is one that
 * was not deleted, with `keptReason` as why. A file one slice kept because a
 * track of a later slice was still on it, and that later slice then deleted,
 * was deleted: it is not listed as kept. A file kept by several slices is
 * listed once. Each slice spells a path as its own track does, so one file
 * can arrive under two spellings: paths are compared folded and shown as
 * they came.
 */
export function removedDuplicatesFiles(sofar: RemovedDuplicatesSofar, keptReason: string): RemovedFilesSofar {
  // The backend's fold on Windows: `/` read as `\`, case ignored.
  // ponytail: folds on every platform; on a case-sensitive disk two files whose
  // paths differ only in case count as one here. Fold per platform if that bites.
  const folded = (path: string): string => path.replaceAll("/", "\\").toLowerCase();
  // Every path that was deleted, then also every one already listed as kept.
  const seen = new Set(sofar.deleted.map(folded));
  const kept = sofar.kept.filter((path) => {
    const key = folded(path);
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
  return {
    removed: sofar.removed,
    extra: [],
    deleted: [...sofar.deleted],
    failed: [...sofar.failed, ...kept.map((path) => ({ path, reason: keptReason }))],
  };
}
