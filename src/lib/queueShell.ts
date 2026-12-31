/**
 * What the Queue panel and the shell say to each other. Everything in it can
 * be sent to another window: the panel is drawn in the main window, or in the
 * Queue's own, and the shell keeps the queue either way.
 */
import type { RowDto, SortColumn } from "@/ipc/types";
import type { QueueEntry, QueueOp } from "./playQueue";

export interface QueueState {
  entries: readonly QueueEntry[];
  /** A track drag from a track list is over the app. */
  dragging: boolean;
  /** Keep this flow going is on: the shell adds fitting tracks itself. */
  keepFlow: boolean;
  /** The library cannot be written to: no new playlist, and no track removed or rated. */
  readOnly: boolean;
  /** Bumped when the library changes, so the rows are read again. */
  libraryGeneration: number;
  /** Edits by track id that are not in the library's rows yet, shown at once. */
  pending: ReadonlyMap<string, Partial<RowDto>>;
  /** The tracks the decks hold, by id. */
  loaded: readonly string[];
  /** The column the queue was last sorted by, while it is still in that order. */
  sort: { column: SortColumn; descending: boolean } | null;
}

export interface QueueActions {
  /** Changes the queue. */
  change: (op: QueueOp) => void;
  /** Puts the unplayed entries in the order of a column. */
  sort: (column: SortColumn, descending: boolean) => void;
  /** The dragged tracks dropped before row `at` (`entries.length` for the end). */
  dropTracks: (at: number) => void;
  /** Loads the entry on PLAYER 1 and plays it. */
  play: (entryId: string) => void;
  /** A queue row is being dragged (its entry id), or no longer is (null). */
  dragEntry: (entryId: string | null) => void;
  toggleKeepFlow: () => void;
  /** Saves every entry, in order, as a new playlist with this name. */
  save: (name: string) => void;
  /** Removes these tracks from the collection and deletes their files, once confirmed. */
  deleteFiles: (trackIds: string[]) => void;
  /** Sets a track's rating. */
  rate: (trackId: string, stars: number) => void;
  /** Shows why something could not be done, in the main window. */
  refuse: (message: string) => void;
}
