/**
 * All Duplicates: File › All Duplicates…, this fork's own screen. It stands
 * beside the Duplicated File Manager and leaves that one as it is.
 *
 * The backend lists every group of tracks with the same title and artist
 * whose lengths are less than 3 s apart, each group best first by its
 * quality order. This screen never re-sorts a group: the first track is the
 * best, and `select all lowest quality` ticks every track but that one.
 *
 * DELETE SELECTED PERMANENTLY asks once, with the number of tracks and the
 * disk space their files take, then removes the ticked tracks from the
 * collection and deletes their files for good. The best unticked copy of
 * each group takes over their playlists and cues. A file a track that stays
 * is still on is kept, and the report afterwards names it.
 */
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";

import { getBackend } from "@/ipc/client";
import type { AllDuplicateGroup, AllDuplicates as DuplicateList } from "@/ipc/types";
import { useTranslation } from "@/i18n";
import {
  addRemovedDuplicates, allButBest, deleteQuestion, formatSize, groupKey, keepListed, needsByteComparison,
  qualityOf, removalsOf, removedDuplicatesFiles, tickedTotals, type RemovedDuplicatesSofar,
} from "@/lib/allDuplicates";
import { removedFilesReport, removeInSlices } from "@/lib/bulkJobs";
import { errorMessage } from "@/lib/errorMessage";
import { formatDuration } from "@/lib/format";
import { useEventCallback } from "@/store/useEventCallback";
import styles from "./AllDuplicates.module.css";

type Translate = ReturnType<typeof useTranslation>;

const NO_GROUPS: readonly AllDuplicateGroup[] = [];
const NO_IDS: ReadonlySet<string> = new Set<string>();

/**
 * One character per track of a group, in order: "1" where `ids` holds it. A
 * string, so a group whose marks did not change is not rendered again.
 */
const marks = (group: AllDuplicateGroup, ids: ReadonlySet<string>): string =>
  group.tracks.map((track) => (ids.has(track.id) ? "1" : "0")).join("");

/**
 * One group: its name and its tracks, best first as the backend sent them.
 * Everything in it is already translated or is the library's own text, so
 * the page's localizer is told to leave it alone.
 */
const Group = memo(function Group({ group, ticks, exact, onTick, t }: {
  group: AllDuplicateGroup;
  ticks: string;
  exact: string;
  onTick: (id: string, ticked: boolean) => void;
  t: Translate;
}) {
  const name = `${group.title}${group.artist ? ` — ${group.artist}` : ""}`;
  return (
    <section className={styles.group} aria-label={name} data-i18n-ignore>
      <header className={styles.groupHead}>{name}</header>
      {group.tracks.map((track, index) => (
        <div key={track.id} className={styles.row} data-missing={!track.present}>
          <input
            type="checkbox"
            aria-label={t("Select {path}", { path: track.path })}
            data-i18n-ignore
            checked={ticks[index] === "1"}
            onChange={(event) => onTick(track.id, event.target.checked)}
          />
          <span>{track.format}</span>
          <span>{qualityOf(track)}</span>
          <span className={styles.number}>{formatDuration(track.durationSec)}</span>
          <span className={styles.number}>{formatSize(track.sizeBytes)}</span>
          <span className={styles.path} title={track.path} data-i18n-ignore>{track.path}</span>
          <span className={styles.flags}>
            {!track.present ? (
              <span className={styles.warning} title={t("The file is not on the disk.")}>{t("Missing")}</span>
            ) : !track.complete ? (
              <span
                className={styles.warning}
                title={t("This file is shorter than the longest copy in its group, or part of its audio is missing.")}
              >{t("Incomplete")}</span>
            ) : null}
            {exact[index] === "1" ? (
              <span
                className={styles.exact}
                title={t("This file is identical, byte for byte, to another file in this group.")}
              >{t("Exact copy")}</span>
            ) : null}
          </span>
        </div>
      ))}
    </section>
  );
});

export function AllDuplicates({ readOnly, generation, onWrote, onFailed, onClose }: {
  /** rekordbox holds the library, or Library Protection is on: nothing is deleted. */
  readOnly: boolean;
  /** The library's generation: the list is read again when it changes. */
  generation: number;
  /** A delete is over: the status line says what it came to and the tree is re-read. */
  onWrote: (said: string) => void;
  onFailed: (said: string) => void;
  onClose: () => void;
}) {
  const t = useTranslation();
  const dialog = useRef<HTMLDialogElement>(null);
  const [found, setFound] = useState<DuplicateList | null>(null);
  const [ticked, setTicked] = useState<ReadonlySet<string>>(NO_IDS);
  /** The tracks found to be exact copies, by the key of the group they were compared in. */
  const [copies, setCopies] = useState<ReadonlyMap<string, ReadonlySet<string>>>(() => new Map<string, ReadonlySet<string>>());
  /** A delete is being asked about or is running. */
  const [busy, setBusy] = useState(false);
  /** What the screen is doing now, or what the last delete came to. */
  const [said, setSaid] = useState("");
  /** False once the screen is closed: nothing more is asked of the backend. */
  const open = useRef(true);
  const wrote = useEventCallback(onWrote);
  // A refusal is said in the screen as well: the status bar is behind it.
  const refuse = useEventCallback((text: string) => {
    if (open.current) setSaid(text);
    onFailed(text);
  });
  /** Stops a running delete between two slices when the screen closes. */
  const stop = useRef<AbortController | null>(null);
  /** The newest read of the list; an older one that answers late is dropped. */
  const reads = useRef(0);
  /** The groups of the last read that was shown: what every tick was made on. */
  const shown = useRef<readonly AllDuplicateGroup[]>(NO_GROUPS);
  /** Set while a delete runs: it reads the list itself once it is over. */
  const deleting = useRef(false);
  /** The groups already compared byte for byte, by key. */
  const compared = useRef(new Set<string>());
  /** The newest comparison run; an older one ends at its next group. */
  const comparing = useRef(0);
  /** Settles when no comparison is reading a file any more. */
  const comparison = useRef<Promise<void>>(Promise.resolve());

  const scan = useCallback(async () => {
    reads.current += 1;
    const turn = reads.current;
    const backend = await getBackend();
    const next = await backend.allDuplicates();
    if (!open.current || turn !== reads.current) return;
    const before = shown.current;
    shown.current = next.groups;
    setFound(next);
    // A tick survives only on a track that is still listed, in a group whose
    // best copy is still the one it was when the tick was made.
    setTicked((current) => keepListed(current, next.groups, before));
  }, []);

  useEffect(() => {
    open.current = true;
    const element = dialog.current;
    const previous = document.activeElement;
    element?.showModal();
    return () => {
      open.current = false;
      stop.current?.abort();
      element?.close();
      if (previous instanceof HTMLElement && previous.isConnected) previous.focus();
    };
  }, []);

  // On open, and again whenever the library changes underneath the list.
  useEffect(() => {
    if (deleting.current) return;
    scan().catch((error: unknown) => refuse(errorMessage(error)));
  }, [scan, generation, refuse]);

  const tick = useCallback((id: string, on: boolean) => {
    setTicked((current) => {
      const next = new Set(current);
      if (on) next.add(id); else next.delete(id);
      return next;
    });
  }, []);

  /**
   * Reads, one group at a time, the groups that can hold exact copies and
   * have not been read yet, and marks the copies. It never changes a tick:
   * the backend's order already puts the copy that stays first.
   */
  const compare = async (groups: readonly AllDuplicateGroup[], run: number) => {
    try {
      const pending = groups.filter((group) => needsByteComparison(group) && !compared.current.has(groupKey(group)));
      if (pending.length === 0) return;
      const backend = await getBackend();
      let done = 0;
      for (const group of pending) {
        if (!open.current || run !== comparing.current) return;
        done += 1;
        setSaid(t("Comparing files {done} of {total}…", { done, total: pending.length }));
        const key = groupKey(group);
        try {
          const sets = await backend.duplicateExactCopies(group.tracks.map((track) => track.id));
          compared.current.add(key);
          if (open.current) setCopies((current) => new Map(current).set(key, new Set(sets.flat())));
        } catch {
          // A comparison that failed marks nothing; the next click tries again.
        }
      }
      if (open.current && run === comparing.current) setSaid("");
    } catch (error) {
      refuse(errorMessage(error));
    }
  };

  const selectLowest = () => {
    if (found === null) return;
    // The newest read, even when it has not been drawn yet: the ticks must
    // match the list that later re-reads compare them with.
    const groups = shown.current;
    // At once, and in place of any ticks made by hand.
    setTicked(allButBest(groups));
    comparing.current += 1;
    const run = comparing.current;
    // One read at a time: a run starts when the one before it has let go.
    comparison.current = comparison.current.then(() => compare(groups, run));
  };

  const remove = async () => {
    // A newer read that is not drawn yet may rank a group anew: a click on the old list does nothing.
    if (readOnly || busy || deleting.current || found === null || found.groups !== shown.current) return;
    const removals = removalsOf(found.groups, ticked);
    if (removals.length === 0) return;
    const ids = removals.map((removal) => removal.track);
    const title = t("All Duplicates");
    deleting.current = true;
    setBusy(true);
    try {
      const backend = await getBackend();
      const preview = await backend.edits.duplicatesDeletePreview(ids);
      if (!open.current) return;
      if (preview.tracks === 0) {
        refuse(t("The ticked tracks are no longer in the collection."));
        return;
      }
      const sure = await backend.confirm(deleteQuestion(preview, removals, t), { yes: t("Delete"), no: t("Cancel"), title });
      if (!sure || !open.current) return;
      const progress = (done: number) => {
        if (open.current) setSaid(t("Deleting {done} of {total}…", { done, total: ids.length }));
      };
      progress(0);
      // No file is deleted while a comparison is still reading it.
      comparing.current += 1;
      await comparison.current;
      if (!open.current) return;
      const control = new AbortController();
      stop.current = control;
      const files: RemovedDuplicatesSofar = { removed: 0, deleted: [], kept: [], failed: [] };
      // Tracks sent so far. Each slice is one transaction and then its files:
      // closing the screen leaves the slices before it done whole.
      let sent = 0;
      let failure: string | null = null;
      try {
        await removeInSlices(
          removals,
          async (slice) => {
            addRemovedDuplicates(files, await backend.edits.removeDuplicatesAndDeleteFiles(slice));
          },
          control.signal,
          (count) => {
            sent = count;
            progress(count);
          },
        );
      } catch (error) {
        failure = errorMessage(error);
      }
      if (failure === null || sent > 0) {
        // Said even when a slice failed, so the slices before it are
        // accounted for. A kept file is reported as one that was not deleted.
        const report = removedFilesReport(
          removedDuplicatesFiles(files, t("Another track in the collection still uses this file, so it was kept.")),
          ids,
          control.signal.aborted && sent < ids.length,
        );
        if (open.current) setSaid(report.status);
        wrote(report.status);
        // A failed slice's error takes the status line next, so what the
        // slices before it did is said in the message box then.
        const box = failure === null
          ? report.details
          : `${report.details ?? report.status}\n${t("The run then failed; the error follows on the status line.")}`;
        if (box !== null) await backend.tell(box, title);
      } else if (open.current) {
        setSaid("");
      }
      if (failure !== null) refuse(failure);
    } catch (error) {
      refuse(errorMessage(error));
    } finally {
      stop.current = null;
      deleting.current = false;
      if (open.current) {
        setBusy(false);
        await scan().catch((error: unknown) => refuse(errorMessage(error)));
      }
    }
  };

  const groups = found?.groups ?? NO_GROUPS;
  const totals = useMemo(() => tickedTotals(groups, ticked), [groups, ticked]);
  const listed = useMemo(() => groups.reduce((count, group) => count + group.tracks.length, 0), [groups]);
  // Why the delete button is greyed, or null when it is not.
  const cannot = readOnly
    ? t("The library is read-only, so nothing can be deleted.")
    : busy
      ? t("A delete is already running.")
      : totals.tracks === 0
        ? t("Tick at least one track first.")
        : null;

  return (
    <dialog
      ref={dialog}
      className={styles.dialog}
      aria-labelledby="all-duplicates-title"
      onCancel={(event) => { event.preventDefault(); onClose(); }}
      onKeyDown={(event) => event.stopPropagation()}
    >
      <h2 id="all-duplicates-title" className={styles.title}>{t("All Duplicates")}</h2>
      <div className={styles.toolbar}>
        <button
          type="button"
          className={styles.button}
          disabled={busy || groups.length === 0}
          title={t("In every group, ticks every track except the best one. Ticks made by hand are replaced.")}
          onClick={selectLowest}
        >{t("select all lowest quality")}</button>
        <span className={styles.said} role="status">{said}</span>
      </div>
      <div className={styles.list}>
        <div className={styles.head}>
          <span />
          <span title={t("The file format. FLAC, WAV and AIFF are lossless: they keep all of the audio. MP3 and M4A are lossy: they leave part of it out to make the file smaller.")}>{t("Format")}</span>
          <span title={t("Lossless files show the bit depth (the bits in each sample) and the sample rate (the samples per second). Lossy files show the bitrate: the kilobits of data per second of audio.")}>{t("Quality")}</span>
          <span className={styles.number}>{t("Duration")}</span>
          <span className={styles.number}>{t("Size")}</span>
          <span>{t("Path")}</span>
          <span />
        </div>
        {found !== null && groups.length === 0 ? <p className={styles.empty}>{t("No duplicates.")}</p> : null}
        {groups.map((group) => {
          const key = groupKey(group);
          return (
            <Group
              key={key}
              group={group}
              ticks={marks(group, ticked)}
              exact={marks(group, copies.get(key) ?? NO_IDS)}
              onTick={tick}
              t={t}
            />
          );
        })}
      </div>
      <footer className={styles.footer}>
        {found === null ? <span className={styles.count} /> : (
          <span className={styles.count}>
            <span>{t("{groups} groups, {tracks} tracks", { groups: groups.length, tracks: listed })}</span>
            <span>{t("{count} ticked ({size})", { count: totals.tracks, size: formatSize(totals.bytes) })}</span>
          </span>
        )}
        <button
          type="button"
          className={styles.danger}
          disabled={cannot !== null}
          title={cannot ?? t("Removes the ticked tracks from the collection and every playlist, and deletes their files from the disk for good. They do not go to the Recycle Bin or Trash.")}
          onClick={() => { void remove(); }}
        >{t("DELETE SELECTED PERMANENTLY")}</button>
        <button type="button" className={styles.button} onClick={onClose}>{t("Close")}</button>
      </footer>
    </dialog>
  );
}
