import { getBackend } from "@/ipc/client";
import type { Backend, ExportProgress, TraktorExportReport, TraktorImportReport } from "@/ipc/types";

type Translate = (text: string, values?: Readonly<Record<string, string | number>>) => string;
type Note = { text: string; failed: boolean; busy?: boolean } | null;

/** How many skipped tracks a report dialog names before it only counts the rest. */
const DETAIL_LINES = 20;

// Each count picks its singular or plural string inside t(), so the
// catalogs translate both forms and build-locales finds both literals.

/** The status line after File › Import Traktor collection. */
export function importTraktorSummary(t: Translate, r: TraktorImportReport): string {
  const parts = [
    t(r.imported === 1 ? "{count} track imported" : "{count} tracks imported", { count: r.imported }),
    r.existing > 0 ? t("{count} already here", { count: r.existing }) : "",
    r.skipped.length > 0 ? t("{count} skipped", { count: r.skipped.length }) : "",
    r.fieldsFilled > 0 ? t(r.fieldsFilled === 1 ? "{count} field filled" : "{count} fields filled", { count: r.fieldsFilled }) : "",
    r.cuesAdded > 0 ? t(r.cuesAdded === 1 ? "{count} cue added" : "{count} cues added", { count: r.cuesAdded }) : "",
    r.loopsAdded > 0 ? t(r.loopsAdded === 1 ? "{count} loop added" : "{count} loops added", { count: r.loopsAdded }) : "",
    t(r.playlistsCreated === 1 ? "{count} playlist" : "{count} playlists", { count: r.playlistsCreated }),
    r.playlistTracksAdded > 0
      ? t(r.playlistTracksAdded === 1 ? "{count} track added to playlists" : "{count} tracks added to playlists", {
        count: r.playlistTracksAdded,
      })
      : "",
  ].filter((part) => part !== "");
  return `${parts.join(", ")}.`;
}

/** The status line after File › Export Collection for Traktor, a separate file. */
export function exportTraktorSummary(t: Translate, r: TraktorExportReport): string {
  return [
    t(r.tracks === 1 ? "Wrote {count} track ({grid} with a beat grid) for Traktor." : "Wrote {count} tracks ({grid} with a beat grid) for Traktor.", {
      count: r.tracks, grid: r.withGrid,
    }),
    t(r.playlists === 1 ? "{count} playlist written." : "{count} playlists written.", { count: r.playlists }),
    r.skipped.length > 0
      ? t(r.skipped.length === 1 ? "{count} track skipped." : "{count} tracks skipped.", { count: r.skipped.length })
      : "",
    r.hotCuesAsMemory > 0
      ? t(r.hotCuesAsMemory === 1 ? "{count} hot cue beyond H became a memory cue." : "{count} hot cues beyond H became memory cues.", {
        count: r.hotCuesAsMemory,
      })
      : "",
  ].filter((part) => part !== "").join(" ");
}

/**
 * The status line after File › Write into Traktor collection: tracks and
 * playlists updated and added, hot cues that became memory cues, the backup.
 */
export function writeTraktorSummary(t: Translate, r: TraktorExportReport): string {
  return [
    t("Updated {updated} and added {added} tracks in the Traktor collection. Backup: {backup}", {
      updated: r.tracksUpdated, added: r.tracksAdded, backup: r.backup ?? "",
    }),
    r.playlistsUpdated + r.playlistsAdded > 0
      ? t("Updated {updated} and added {added} playlists.", { updated: r.playlistsUpdated, added: r.playlistsAdded })
      : "",
    r.hotCuesAsMemory > 0
      ? t(r.hotCuesAsMemory === 1 ? "{count} hot cue beyond H became a memory cue." : "{count} hot cues beyond H became memory cues.", {
        count: r.hotCuesAsMemory,
      })
      : "",
  ].filter((part) => part !== "").join(" ");
}

/**
 * A report dialog's body: the skipped tracks, at most twenty of them and a
 * count of the rest, then the `extra` notes.
 */
export function reportDetails(skipped: readonly string[], extra: readonly string[]): string {
  const lines = skipped.slice(0, DETAIL_LINES);
  if (skipped.length > DETAIL_LINES) lines.push(`…and ${skipped.length - DETAIL_LINES} more`);
  return [...lines, ...extra].join("\n");
}

const counts = (p: ExportProgress) => ({ done: p.done.toLocaleString(), total: p.total.toLocaleString() });

/** An import's progress: the backend reports tracks done of total. */
const importProgress = (t: Translate) => (p: ExportProgress) =>
  p.total > 0 ? t("Importing {done} of {total} tracks…", counts(p)) : t("Importing…");

/** An export's progress: reading every track's beat grid, then writing the file. */
const exportProgress = (t: Translate) => (p: ExportProgress) =>
  p.state === "reading" ? t("Reading beat grids {done} of {total}…", counts(p)) : t("Writing the Traktor collection…");

/** Runs one Traktor job with the backend's progress on the status line. */
async function withProgress(
  setNote: (note: Note) => void,
  progress: (p: ExportProgress) => string,
  failure: string,
  job: (backend: Backend) => Promise<void>,
): Promise<void> {
  let stopProgress = () => {};
  let finished = false;
  try {
    const backend = await getBackend();
    stopProgress = backend.onImportProgress((p) => {
      if (!finished) setNote({ text: progress(p), failed: false, busy: true });
    });
    await job(backend);
  } catch (e) {
    setNote({ text: e instanceof Error ? e.message : failure, failed: true });
  } finally {
    finished = true;
    stopProgress();
  }
}

/**
 * File › Import Traktor collection: picks a `collection.nml` and imports only
 * what the library lacks. What landed goes to `landed` (playlist tree,
 * Auto Analysis); anything skipped or changed on the way in (smart
 * playlists, hot cues that became memory cues, beat grids left to analysis,
 * Traktor's AutoGrid cues)
 * is listed in a dialog afterwards.
 */
export async function importTraktorCollection(
  t: Translate,
  setNote: (note: Note) => void,
  landed: (backend: Backend, imported: TraktorImportReport) => Promise<void>,
): Promise<void> {
  setNote({ text: t("Choosing a Traktor collection…"), failed: false });
  await withProgress(setNote, importProgress(t), "That Traktor collection could not be imported.", async (backend) => {
    const imported = await backend.importTraktor();
    if (imported === null) {
      setNote(null);
      return;
    }
    setNote({ text: importTraktorSummary(t, imported), failed: false });
    await landed(backend, imported);
    const extra = [
      ...imported.smartListsSkipped.map((name) => t("Smart playlist not imported: {name}", { name })),
      ...(imported.hotCuesAsMemory > 0
        ? [t("Hot cues moved to memory cues because their slot was taken: {count}", { count: imported.hotCuesAsMemory })]
        : []),
      ...(imported.gridsNotImported > 0
        ? [t("Traktor beat grids not imported (analysis sets the grid): {count}", { count: imported.gridsNotImported })]
        : []),
      ...(imported.autoGridCuesSkipped > 0
        ? [t("Traktor's automatic AutoGrid cues skipped: {count}", { count: imported.autoGridCuesSkipped })]
        : []),
    ];
    if (imported.skipped.length > 0 || extra.length > 0) {
      await backend.tell(reportDetails(imported.skipped, extra), t("Import Traktor collection"));
    }
  });
}

/** File › Export Collection for Traktor: a separate `.nml` file where the save dialog says. */
export async function exportForTraktor(t: Translate, setNote: (note: Note) => void): Promise<void> {
  setNote({ text: t("Choosing where to write the Traktor collection…"), failed: false });
  await withProgress(setNote, exportProgress(t), "The Traktor collection could not be written.", async (backend) => {
    const written = await backend.exportTraktorNml();
    if (written === null) {
      setNote(null);
      return;
    }
    setNote({ text: exportTraktorSummary(t, written), failed: false });
    if (written.skipped.length > 0) {
      await backend.tell(reportDetails(written.skipped, []), t("Export Collection for Traktor"));
    }
  });
}

/**
 * File › Write into Traktor collection: finds Traktor's own `collection.nml`,
 * lets the user confirm or pick another, asks before writing, then merges the
 * collection into it. The backend refuses while Traktor runs and backs the
 * file up first; Cancel at any step writes nothing.
 */
export async function writeIntoTraktor(t: Translate, setNote: (note: Note) => void): Promise<void> {
  setNote({ text: t("Choosing the Traktor collection to write into…"), failed: false });
  await withProgress(setNote, exportProgress(t), "The Traktor collection could not be written.", async (backend) => {
    const found = await backend.traktorDefaultCollection();
    const path = await backend.chooseTraktorCollection(found?.path ?? null);
    if (path === null) {
      setNote(null);
      return;
    }
    const ok = await backend.confirm(
      t("Write the rbxport collection into {path}? Traktor must be closed. A backup is saved first in Backup/rbxtrakt next to it.", { path }),
      { yes: t("Write"), no: t("Cancel"), title: t("Write into Traktor collection") },
    );
    if (!ok) {
      setNote(null);
      return;
    }
    const written = await backend.writeTraktorCollection(path);
    setNote({ text: writeTraktorSummary(t, written), failed: false });
    if (written.skipped.length > 0) {
      await backend.tell(reportDetails(written.skipped, []), t("Write into Traktor collection"));
    }
  });
}
