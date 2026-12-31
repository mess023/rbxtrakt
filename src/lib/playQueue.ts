/**
 * The queue: tracks lined up to play next on deck 1.
 *
 * Tracks are dragged into the Queue panel from any track list. With Play
 * queue switched on in deck 1, the end of a track loads the first entry that
 * has not been played yet and plays it. An entry started on deck 1 from the
 * queue stays in the list, marked played (drawn grey), so it can be played
 * again by hand but is never picked as the next one.
 *
 * Each entry keeps a snapshot of its row, so the panel can list it and deck 1
 * can load it after a restart, before any track list has been read. The same
 * track can be queued more than once; each entry has its own id.
 *
 * Pure transitions only, so the ordering rules are testable without a deck.
 */
import type { RowDto } from "@/ipc/types";

export interface QueueEntry {
  /** The entry's own id, not the track's: one track can be queued twice. */
  id: string;
  /** The track as it was when it was queued. `row.id` is the track id. */
  row: RowDto;
  /** Started from the queue: on deck 1, or by AutoMix on either deck. */
  played: boolean;
}

/**
 * The most entries the queue holds. Each keeps a full row, and the queue is
 * stored with the session under one localStorage quota: a session that does
 * not fit is not saved at all. Adding stops here, and a restore is cut here.
 */
export const QUEUE_LIMIT = 1000;

/** The entry Play queue plays next: the first, top to bottom, not yet played. */
export function nextUnplayed(entries: readonly QueueEntry[]): QueueEntry | null {
  return entries.find((entry) => !entry.played) ?? null;
}

/** Keep this flow going adds tracks while fewer than this many are unplayed, */
const FLOW_BELOW = 5;
/** this many at a time, */
export const FLOW_ADD = 3;
/** that fit this many tracks at the end of the queue. */
const FLOW_SEEDS = 6;

/** Whether Keep this flow going has to add tracks, and there is room for them. */
export function flowWanted(entries: readonly QueueEntry[]): boolean {
  return entries.length < QUEUE_LIMIT && entries.filter((entry) => !entry.played).length < FLOW_BELOW;
}

/** The ids of the tracks the next ones have to fit: the last of the queue, played or not. */
export function flowSeeds(entries: readonly QueueEntry[]): string[] {
  return entries.slice(-FLOW_SEEDS).map((entry) => entry.row.id);
}

/**
 * The queue with `rows`, found by Keep this flow going, at its end. They
 * follow the track `after` in key, and each other. If the queue has another
 * last track by now, or one of them was queued by hand, they no longer do: then
 * it is the queue as it was, as a new list, which has the shell look again.
 */
export function addFlow(entries: readonly QueueEntry[], rows: readonly RowDto[], after: string | undefined): QueueEntry[] {
  const fits = entries.at(-1)?.row.id === after && !rows.some((row) => entries.some((entry) => entry.row.id === row.id));
  return fits ? queueRows(entries, rows, entries.length) : [...entries];
}

/**
 * `rows` as new, unplayed entries, inserted before index `at`: as many as fit
 * under `QUEUE_LIMIT`.
 */
export function queueRows(entries: readonly QueueEntry[], rows: readonly RowDto[], at: number): QueueEntry[] {
  const index = Math.max(0, Math.min(at, entries.length));
  const added = rows.slice(0, Math.max(0, QUEUE_LIMIT - entries.length)).map((row) => ({ id: crypto.randomUUID(), row, played: false }));
  return [...entries.slice(0, index), ...added, ...entries.slice(index)];
}

/** The entries in `ids` marked played, or unplayed with `played` false. */
export function markPlayed(entries: readonly QueueEntry[], ids: Iterable<string>, played = true): QueueEntry[] {
  const marked = new Set(ids);
  return entries.map((entry) => (marked.has(entry.id) && entry.played !== played ? { ...entry, played } : entry));
}

/** Every played mark taken off. */
export function clearPlayed(entries: readonly QueueEntry[]): QueueEntry[] {
  return markPlayed(entries, entries.map((entry) => entry.id), false);
}

/**
 * The entries in `ids` moved, in their own order, into the gap before index
 * `at` of the list as it was before the move (`entries.length` for the end).
 */
export function moveEntries(entries: readonly QueueEntry[], ids: ReadonlySet<string>, at: number): QueueEntry[] {
  const moving = entries.filter((entry) => ids.has(entry.id));
  if (moving.length === 0) return [...entries];
  const stays = (entry: QueueEntry) => !ids.has(entry.id);
  return [...entries.slice(0, at).filter(stays), ...moving, ...entries.slice(at).filter(stays)];
}

/**
 * The unplayed entries in a random order, over the places they held between
 * them. Played entries stay where they are. `random` is `Math.random`, or a
 * test's own.
 */
export function shuffleUnplayed(entries: readonly QueueEntry[], random: () => number = Math.random): QueueEntry[] {
  const pool = entries.filter((entry) => !entry.played);
  return entries.map((entry) => (entry.played ? entry : pool.splice(Math.floor(random() * pool.length), 1)[0] ?? entry));
}

/**
 * The unplayed entries in the order `ids` has their tracks, over the places
 * they held between them. Played entries stay where they are. A track that is
 * not in `ids` comes last; copies of a track keep their order.
 */
export function sortUnplayed(entries: readonly QueueEntry[], ids: readonly string[]): QueueEntry[] {
  const rank = new Map(ids.map((id, at) => [id, at]));
  const of = (entry: QueueEntry) => rank.get(entry.row.id) ?? ids.length;
  const sorted = entries.filter((entry) => !entry.played).sort((a, b) => of(a) - of(b));
  return entries.map((entry) => (entry.played ? entry : sorted.shift() ?? entry));
}

/** Whether the unplayed entries are all among `ids`, entry ids, and in that order. */
export function followsOrder(entries: readonly QueueEntry[], ids: readonly string[]): boolean {
  const rank = new Map(ids.map((id, at) => [id, at]));
  let last = -1;
  return entries.filter((entry) => !entry.played).every((entry) => {
    const at = rank.get(entry.id) ?? -1;
    const follows = at > last;
    last = at;
    return follows;
  });
}

/** A change made in the Queue panel, which may be in a window of its own. */
export type QueueOp =
  | { kind: "remove" | "unplayed"; ids: readonly string[] }
  | { kind: "move"; ids: readonly string[]; at: number }
  | { kind: "clearPlayed" | "shuffle" };

export function applyQueueOp(entries: readonly QueueEntry[], op: QueueOp): QueueEntry[] {
  switch (op.kind) {
    case "remove": return removeEntries(entries, new Set(op.ids));
    case "unplayed": return markPlayed(entries, op.ids, false);
    case "move": return moveEntries(entries, new Set(op.ids), op.at);
    case "clearPlayed": return clearPlayed(entries);
    case "shuffle": return shuffleUnplayed(entries);
  }
}

export function removeEntries(entries: readonly QueueEntry[], ids: ReadonlySet<string>): QueueEntry[] {
  return entries.filter((entry) => !ids.has(entry.id));
}

/**
 * The queue without the tracks in `gone`, and the entry to go on with in place
 * of the track `playing`, one of them: the first unplayed one below its row,
 * or else the first unplayed one there is.
 */
export function withoutTracks(
  entries: readonly QueueEntry[], gone: ReadonlySet<string>, playing: string | null,
): { left: QueueEntry[]; next: QueueEntry | null } {
  const stays = (entry: QueueEntry) => !gone.has(entry.row.id);
  const left = entries.filter(stays);
  // Of a track queued twice, the copy that plays is the last one marked played.
  const played = entries.map((entry) => (entry.played ? entry.row.id : null)).lastIndexOf(playing ?? "");
  const at = played >= 0 ? played : entries.findIndex((entry) => entry.row.id === playing);
  return { left, next: nextUnplayed(entries.slice(at + 1).filter(stays)) ?? nextUnplayed(left) };
}

/**
 * A stored queue made safe to show: entries that are not objects with an id
 * and a row carrying a string id, title and artist are dropped, as are repeated
 * entry ids, and the list stops at `QUEUE_LIMIT`.
 */
export function sanitiseQueue(value: unknown): QueueEntry[] {
  if (!Array.isArray(value)) return [];
  const seen = new Set<string>();
  const entries: QueueEntry[] = [];
  for (const item of value) {
    if (entries.length >= QUEUE_LIMIT) break;
    if (typeof item !== "object" || item === null) continue;
    const { id, row, played } = item as { id?: unknown; row?: unknown; played?: unknown };
    if (typeof id !== "string" || seen.has(id) || typeof row !== "object" || row === null) continue;
    const fields = row as { id?: unknown; title?: unknown; artist?: unknown };
    if (typeof fields.id !== "string" || typeof fields.title !== "string" || typeof fields.artist !== "string") continue;
    // Date labels are formatted for the locale of the day; the list reads them again.
    const { dateLabels: _oldLocale, ...kept } = row as RowDto;
    seen.add(id);
    entries.push({ id, row: kept, played: played === true });
  }
  return entries;
}
