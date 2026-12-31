/**
 * The Queue panel: the tracks lined up to play next on deck 1, opened from
 * the Queue box at the top of the icon column. Not a rekordbox panel; it
 * takes the place My Tag and Information share, or has a window of its own.
 *
 * - The list has the track list's columns, with a layout of its own, and shows
 *   each track as the library has it now: see `QueueTable`.
 * - A click on a heading sorts the unplayed rows themselves.
 * - Tracks dragged in from a track list land where they are dropped; a drop
 *   below the rows adds them at the end. The same track may be queued twice.
 * - Rows drag up and down the queue, and onto PLAYER 1, which plays them.
 * - A double-click (or Enter) loads the row on PLAYER 1 and plays it.
 * - Delete, ⌫ or Remove from queue in the right-click menu take the selected
 *   rows out, without asking: the queue is not library data.
 * - Remove from Collection and Delete File is the track list's own command,
 *   for the selected rows that are in the collection. The shell asks first.
 * - A row started on deck 1 from the queue is drawn grey (played) and stays;
 *   Play queue skips it. Mark as unplayed and Clear played marks undo that.
 * - Shuffle puts the unplayed rows in a random order.
 * - Keep this flow going has the shell add fitting tracks when few are left.
 * - Save as playlist asks for a name and makes an ordinary playlist of every
 *   row, in this order.
 *
 * The list itself is the shell's state (`entries`, changed through `actions`),
 * so it survives the panel closing and is kept in the session.
 */
import { useEffect, useRef, useState, type FormEvent, type SVGProps } from "react";

import { useTranslation } from "@/i18n";
import type { QueueActions, QueueState } from "@/lib/queueShell";
import { useTooltip } from "@/store/usePreferences";
import dialog from "@/components/ConfirmDialog.module.css";
import styles from "./QueuePanel.module.css";
import { QueueTable } from "./QueueTable";

export interface QueuePanelProps extends QueueState {
  /** Everything the panel does; one stable object, as the rows are memoised on it. */
  actions: QueueActions;
  /** Drawn in its own window. */
  detached: boolean;
  /** To a window of its own, or from there back into the main window. */
  onDetach: () => void;
  /** Its window stays above every other. */
  pinned?: boolean;
  /** Only the window has something to pin. */
  onPin?: (() => void) | undefined;
}

export function QueuePanel({ actions, detached, onDetach, pinned = false, onPin, keepFlow, ...list }: QueuePanelProps) {
  const tip = useTooltip();
  const [naming, setNaming] = useState(false);
  const { entries, readOnly } = list;
  const unplayed = entries.filter((entry) => !entry.played).length;
  const detachLabel = detached ? "Put the queue back in the main window" : "Open the queue in its own window";

  return (
    <section className={styles.panel} aria-label="Queue">
      <div className={styles.header}>
        <span className={styles.heading}>Queue</span>
        <button
          type="button"
          className={styles.save}
          disabled={unplayed < 2}
          title={tip("Put the tracks that have not been played in a random order. Played rows stay where they are.")}
          onClick={() => actions.change({ kind: "shuffle" })}
        >
          Shuffle
        </button>
        <button
          type="button"
          className={styles.save}
          disabled={entries.length === 0 || readOnly}
          title={tip("Save every track in the queue, in this order, as a new playlist.")}
          onClick={() => setNaming(true)}
        >
          Save as playlist
        </button>
        {onPin ? (
          <button
            type="button"
            className={`${styles.save} ${styles.icon}`}
            aria-label="Keep the window on top"
            aria-pressed={pinned}
            title={tip("Keep the Queue window above every other window, also while you work in another program.")}
            onClick={onPin}
          >
            <PinIcon />
          </button>
        ) : null}
        <button type="button" className={`${styles.save} ${styles.icon}`} aria-label={detachLabel} title={tip(detachLabel)} onClick={onDetach}>
          {detached ? <DockIcon /> : <DetachIcon />}
        </button>
      </div>
      <div className={styles.flow}>
        <button
          type="button"
          className={styles.save}
          aria-pressed={keepFlow}
          title={tip("Keep this flow going: while a player plays and fewer than 5 tracks in the queue are unplayed, 3 new ones are added from your collection. They fit the last 6 tracks in the queue: the same genre and within 5% of their average BPM. Each is in a key that mixes with the track before it. Tracks with a My Tag in common come first.")}
          // Without the click event, which cannot be posted to another window.
          onClick={() => actions.toggleKeepFlow()}
        >
          Keep this flow going
        </button>
      </div>
      <QueueTable {...list} actions={actions} />
      {naming ? (
        <SaveQueueDialog
          onCancel={() => setNaming(false)}
          onSave={(name) => { setNaming(false); actions.save(name); }}
        />
      ) : null}
    </section>
  );
}

const icon: SVGProps<SVGSVGElement> = {
  viewBox: "0 0 12 12", "aria-hidden": true, focusable: false, fill: "none", stroke: "currentColor", strokeWidth: 1.2,
};
/** An arrow out of a window's corner, */
const DetachIcon = () => <svg {...icon}><path d="M5 2H1.6v8.4H10V7M7 1.6h3.4V5M10.2 1.8 5.4 6.6" /></svg>;
/** and back into it. */
const DockIcon = () => <svg {...icon}><path d="M5 2H1.6v8.4H10V7M8.8 6.6H5.4V3.2M5.6 6.4l4.8-4.8" /></svg>;
const PinIcon = () => <svg {...icon}><path d="M4 1.6h4M4.6 1.6v3.6L3 7h6L7.4 5.2V1.6M6 7v3.8" /></svg>;

/** Asks the new playlist's name, in the app's own dialog style. */
function SaveQueueDialog({ onSave, onCancel }: { onSave: (name: string) => void; onCancel: () => void }) {
  const t = useTranslation();
  const [name, setName] = useState(() => t("Queue"));
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => { input.current?.select(); }, []);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (name.trim() !== "") onSave(name.trim());
  };
  const title = t("Save the queue as a playlist");
  return (
    <div className={dialog.backdrop} role="presentation">
      <form className={dialog.window} role="dialog" aria-modal="true" aria-label={title} onSubmit={submit}
        onKeyDown={(event) => {
          if (event.key !== "Escape") return;
          event.preventDefault();
          onCancel();
        }}>
        <div className={dialog.title}>{title}</div>
        <label className={styles.nameLabel}>
          <span>Playlist name</span>
          <input ref={input} className={styles.nameInput} value={name} maxLength={256} autoFocus
            onChange={(event) => setName(event.target.value)} />
        </label>
        <div className={dialog.buttons}>
          <button type="button" className={dialog.button} onClick={onCancel}>Cancel</button>
          <button type="submit" className={`${dialog.button} ${dialog.primary}`} disabled={name.trim() === ""}>Save</button>
        </div>
      </form>
    </div>
  );
}
