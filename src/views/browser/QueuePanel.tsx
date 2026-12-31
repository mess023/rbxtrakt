/**
 * The Queue panel: the tracks lined up to play next on deck 1, opened from
 * the Queue box at the top of the icon column. Not a rekordbox panel; it
 * takes the place My Tag and Information share.
 *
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
 * The list itself is the shell's state (`entries`, changed through
 * `onChange`), so it survives the panel closing and is kept in the session.
 */
import { useEffect, useRef, useState, type FormEvent } from "react";

import { ContextMenu } from "@/components/ContextMenu";
import { useTranslation } from "@/i18n";
import { SEPARATOR } from "@/lib/contextMenus";
import {
  clearPlayed, markPlayed, moveEntries, removeEntries, shuffleUnplayed, type QueueEntry,
} from "@/lib/playQueue";
import { applyClick, clickSettles, cursorOf, emptySelection, pressModifier, pressSelects, type SelectionState } from "@/lib/selection";
import { detectPlatform } from "@/lib/shortcuts";
import { useTooltip } from "@/store/usePreferences";
import dialog from "@/components/ConfirmDialog.module.css";
import styles from "./QueuePanel.module.css";

const MAC = detectPlatform().mac;

type MenuAction = "remove" | "unplayed" | "clearPlayed" | "deleteFiles";

export interface QueuePanelProps {
  entries: readonly QueueEntry[];
  /** Changes the queue; handed the list as it stands. */
  onChange: (update: (entries: QueueEntry[]) => QueueEntry[]) => void;
  /** A track drag from a track list is over the app. */
  dragging: boolean;
  /** The dragged tracks dropped before row `at` (`entries.length` for the end). */
  onDropTracks: (at: number) => void;
  /** Loads the entry on PLAYER 1 and plays it. */
  onPlay: (entry: QueueEntry) => void;
  /** A queue row is being dragged (its entry id), or no longer is (null). */
  onDragEntry: (id: string | null) => void;
  /** Keep this flow going is on: the shell adds fitting tracks itself. */
  keepFlow: boolean;
  onKeepFlow: () => void;
  /** Saves every entry, in order, as a new playlist with this name. */
  onSave: (name: string) => void;
  /** Removes these tracks from the collection and deletes their files, once confirmed. */
  onDeleteFiles: (trackIds: string[]) => void;
  /** The library cannot be written to: no new playlist, and no track removed. */
  readOnly: boolean;
}

export function QueuePanel({
  entries, onChange, dragging, onDropTracks, onPlay, onDragEntry, keepFlow, onKeepFlow, onSave, onDeleteFiles, readOnly,
}: QueuePanelProps) {
  const tip = useTooltip();
  const [selection, setSelection] = useState<SelectionState>(emptySelection);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [dropAt, setDropAt] = useState<number | null>(null);
  const [naming, setNaming] = useState(false);
  /** The entries being dragged inside the queue, while they are. */
  const moving = useRef<ReadonlySet<string> | null>(null);

  // Entries removed elsewhere leave the selection.
  const selected = new Set(entries.filter((e) => selection.ids.has(e.id)).map((e) => e.id));

  const select = (event: React.MouseEvent, entry: QueueEntry, index: number) => {
    const modifier = pressModifier(event, MAC);
    const cursor = cursorOf(selection);
    const range = modifier === "range" && cursor !== null
      ? entries.slice(Math.min(cursor, index), Math.max(cursor, index) + 1).map((e) => e.id)
      : undefined;
    setSelection((state) => applyClick(state, { id: entry.id, index }, modifier, range));
  };

  const remove = () => {
    if (selected.size === 0) return;
    onChange((list) => removeEntries(list, selected));
    setSelection(emptySelection);
  };

  // A device's or a folder's file has no numeric id and is not in the collection.
  const inCollection = [...new Set(entries.filter((e) => selected.has(e.id) && /^\d+$/.test(e.row.id)).map((e) => e.row.id))];

  const choose = (action: MenuAction) => {
    if (action === "remove") remove();
    else if (action === "deleteFiles") onDeleteFiles(inCollection);
    else if (action === "unplayed") onChange((list) => markPlayed(list, selected, false));
    else onChange(clearPlayed);
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === "Delete" || event.key === "Backspace") {
      event.preventDefault();
      remove();
    } else if (event.key === "Enter") {
      const first = entries.find((e) => selected.has(e.id));
      if (!first) return;
      event.preventDefault();
      onPlay(first);
    } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
      event.preventDefault();
      // The track list and the deck read the arrows from window; React's
      // stopPropagation stops the native event at the root, before window.
      event.stopPropagation();
      const step = event.key === "ArrowDown" ? 1 : -1;
      const cursor = cursorOf(selection);
      const index = Math.max(0, Math.min(entries.length - 1, (cursor ?? (step > 0 ? -1 : entries.length)) + step));
      const target = entries[index];
      if (target) setSelection(applyClick(selection, { id: target.id, index }, "none"));
    }
  };

  // Where a drop lands: before the row under the pointer, or after it on its
  // lower half; past the rows, at the end.
  const dropIndex = (event: React.DragEvent): number => {
    const row = event.target instanceof Element ? event.target.closest<HTMLElement>("[data-index]") : null;
    if (!row) return entries.length;
    const index = Number(row.dataset.index);
    const box = row.getBoundingClientRect();
    return event.clientY > box.top + box.height / 2 ? index + 1 : index;
  };
  const takesDrop = () => moving.current !== null || dragging;

  const dragOver = (event: React.DragEvent) => {
    if (!takesDrop()) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = moving.current ? "move" : "copy";
    setDropAt(dropIndex(event));
  };
  const drop = (event: React.DragEvent) => {
    if (!takesDrop()) return;
    event.preventDefault();
    const at = dropIndex(event);
    const inside = moving.current;
    setDropAt(null);
    if (inside) {
      onChange((list) => moveEntries(list, inside, at));
      // The moved rows stay selected, with the cursor on the first of them
      // where it now is, so a shift-click ranges from there.
      const first = moveEntries(entries, inside, at).findIndex((e) => inside.has(e.id));
      setSelection({ ids: new Set(inside), anchorIndex: first, cursorIndex: first });
    } else onDropTracks(at);
  };
  const endDrag = () => {
    moving.current = null;
    setDropAt(null);
    onDragEntry(null);
  };

  const unplayed = entries.filter((e) => !e.played).length;
  const anyPlayed = entries.some((e) => e.played);
  const selectedPlayed = entries.some((e) => e.played && selected.has(e.id));

  return (
    <section className={styles.panel} aria-label="Queue">
      <div className={styles.header}>
        <span className={styles.heading}>Queue</span>
        <button
          type="button"
          className={styles.save}
          disabled={unplayed < 2}
          title={tip("Put the tracks that have not been played in a random order. Played rows stay where they are.")}
          onClick={() => {
            onChange((list) => shuffleUnplayed(list));
            // The selection's cursor is a row number, which no longer fits.
            setSelection(emptySelection);
          }}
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
      </div>
      <div className={styles.flow}>
        <button
          type="button"
          className={styles.save}
          aria-pressed={keepFlow}
          title={tip("Keep this flow going: while a player plays and fewer than 5 tracks in the queue are unplayed, 3 new ones are added from your collection. They fit the last 6 tracks in the queue: the same genre and within 5% of their average BPM. Each is in a key that mixes with the track before it. Tracks with a My Tag in common come first.")}
          onClick={onKeepFlow}
        >
          Keep this flow going
        </button>
      </div>
      <div
        className={styles.list}
        data-testid="queue-drop"
        onDragOver={dragOver}
        onDragLeave={(event) => {
          if (!(event.relatedTarget instanceof Node && event.currentTarget.contains(event.relatedTarget))) setDropAt(null);
        }}
        onDrop={drop}
      >
        <div role="listbox" aria-label="Queue" aria-multiselectable="true" tabIndex={0} className={styles.options} onKeyDown={onKeyDown}>
          {entries.map((entry, index) => (
            <div
              key={entry.id}
              role="option"
              aria-selected={selected.has(entry.id)}
              className={styles.row}
              data-index={index}
              data-played={entry.played ? "" : undefined}
              data-selected={selected.has(entry.id) ? "" : undefined}
              data-drop={dropAt === index ? "above" : dropAt === entries.length && index === entries.length - 1 ? "below" : undefined}
              title={tip(entry.played ? "Played from the queue. Double-click to play it again." : "Double-click to play it on PLAYER 1.")}
              draggable
              onMouseDown={(event) => { if (pressSelects(event, selected.has(entry.id), MAC)) select(event, entry, index); }}
              onClick={(event) => { if (clickSettles(event, selected.has(entry.id), MAC)) select(event, entry, index); }}
              onDoubleClick={() => onPlay(entry)}
              onContextMenu={(event) => {
                event.preventDefault();
                setMenu({ x: event.clientX, y: event.clientY });
              }}
              onDragStart={(event) => {
                moving.current = selected.has(entry.id) ? selected : new Set([entry.id]);
                event.dataTransfer.effectAllowed = "copyMove";
                // WebKit starts no drag without data.
                event.dataTransfer.setData("text/plain", entry.row.id);
                onDragEntry(entry.id);
              }}
              onDragEnd={endDrag}
            >
              <span className={styles.title} data-i18n-ignore>{entry.row.title}</span>
              <span className={styles.artist} data-i18n-ignore>{entry.row.artist}</span>
            </div>
          ))}
        </div>
        {entries.length === 0 ? <p className={styles.empty}>Drag tracks here to play them next.</p> : null}
      </div>
      {menu ? (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          label="Queue"
          context={{ inPlaylist: false, hasFile: false, readOnly: false }}
          rows={[
            { label: "Remove from queue", action: selected.size > 0 ? "remove" as const : null },
            { label: "Mark as unplayed", action: selectedPlayed ? "unplayed" as const : null },
            { label: "Clear played marks", action: anyPlayed ? "clearPlayed" as const : null },
            SEPARATOR,
            { label: "Remove from Collection and Delete File", action: inCollection.length > 0 && !readOnly ? "deleteFiles" as const : null },
          ]}
          onClose={() => setMenu(null)}
          onChoose={choose}
        />
      ) : null}
      {naming ? (
        <SaveQueueDialog
          onCancel={() => setNaming(false)}
          onSave={(name) => { setNaming(false); onSave(name); }}
        />
      ) : null}
    </section>
  );
}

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
