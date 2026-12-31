/**
 * The Queue panel's list: the queue's entries under the track list's columns.
 *
 * The rows, cells and column rules are the track list's. What differs:
 *
 * - `#` is the place in the queue, and a click on it sorts nothing.
 * - A click on another heading puts the queue itself in that order. The
 *   second click reverses it; there is no third state to go back to.
 * - Rows go by entry id, never by track id: a track can be queued twice.
 * - Only the rating can be changed here.
 *
 * It changes nothing itself: all of it goes through `actions`, to a shell that
 * may be in another window.
 */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { defaultRangeExtractor, useVirtualizer, type Range } from "@tanstack/react-virtual";

import { ContextMenu } from "@/components/ContextMenu";
import { SortDownIcon, SortUpIcon } from "@/components/icons";
import type { RowDto, SortColumn } from "@/ipc/types";
import { EXTRA_COLUMNS, FIXED_WIDTH, reorderTarget, type ColumnKey, type ColumnSpec } from "@/lib/columns";
import { SEPARATOR } from "@/lib/contextMenus";
import { createDragAutoscroll } from "@/lib/dragAutoscroll";
import { browseListVars, browseRowScale, browserKeyDisplay } from "@/lib/preferences";
import type { QueueActions, QueueState } from "@/lib/queueShell";
import { applyClick, cursorOf, pressModifier, type ClickModifier, type SelectionState } from "@/lib/selection";
import { detectPlatform } from "@/lib/shortcuts";
import { nextSort, NO_SORT } from "@/lib/viewSpec";
import { useColorNames } from "@/store/useColorNames";
import { useColumns } from "@/store/useColumns";
import { useEventCallback } from "@/store/useEventCallback";
import { usePreferences, useTooltip } from "@/store/usePreferences";
import { inCollection, useQueueRows } from "@/store/useQueueRows";
import { ColumnMenu } from "./ColumnMenu";
import { COL_HEADER_H, gridOf, headingsOf, previewBand, ROW_H, totalWidthOf, TrackRow } from "./TrackTable";
import table from "./TrackTable.module.css";
import styles from "./QueueTable.module.css";

const MAC = detectPlatform().mac;
const noop = () => {};
const never = () => false;

/** Under a stored snapshot: one from before a field existed must still draw. */
const BLANK: RowDto = {
  id: "", trackNo: 0, title: "", artist: "", album: "", genre: "", label: "", comment: "", bpmX100: 0, key: "",
  durationSec: 0, rating: 0, analysed: 0, dateAdded: "", releaseDate: "", hotCues: [], artworkHue: 0, hasArtwork: false,
};

type MenuAction = "remove" | "unplayed" | "clearPlayed" | "deleteFiles";

/** The selected entries and the one the keys go from, by id: the order changes under them. */
interface QueueSelection { ids: ReadonlySet<string>; cursor: string | null }
const NOTHING: QueueSelection = { ids: new Set(), cursor: null };

export interface QueueTableProps extends Omit<QueueState, "keepFlow"> {
  actions: QueueActions;
}

export function QueueTable({
  entries, dragging, readOnly, libraryGeneration, pending, loaded, sort, actions,
}: QueueTableProps) {
  const tip = useTooltip();
  const preferences = usePreferences();
  const { columns, toggle, move, resize, autoSize, autoSizeEvery, squeeze } = useColumns("queue");
  const extraColumns = useMemo(
    () => [...EXTRA_COLUMNS, "dateAdded", "releaseDate"].filter((key) => columns.some((column) => column.key === key)),
    [columns],
  );
  const current = useQueueRows(entries, extraColumns, libraryGeneration, pending);
  const rows = useMemo(
    () => entries.map((entry, index): RowDto => ({ ...BLANK, ...(current.get(entry.row.id) ?? entry.row), trackNo: index + 1 })),
    [entries, current],
  );
  const onDeck = useMemo(() => new Set(loaded), [loaded]);
  const colorNames = useColorNames(columns.some((column) => column.key === "color") ? undefined : null);

  const [selection, setSelection] = useState(NOTHING);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [columnMenu, setColumnMenu] = useState<{ x: number; y: number; target: ColumnKey } | null>(null);
  const [dropAt, setDropAt] = useState<number | null>(null);
  /** The entry a drag started from, whose row stays mounted: `dragend` goes to it. */
  const [dragSource, setDragSource] = useState<string | null>(null);
  /** The entries being dragged inside the queue, while they are. */
  const moving = useRef<ReadonlySet<string> | null>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const rowsRef = useRef<HTMLDivElement>(null);

  // Entries removed elsewhere leave the selection.
  const picked = entries.filter((entry) => selection.ids.has(entry.id));
  const selected = new Set(picked.map((entry) => entry.id));

  const rowH = Math.round(ROW_H * browseRowScale(preferences.view.browseFontSize, preferences.view.browseLineSpace));
  const band = previewBand(rowH);
  const pinned = dragSource === null ? -1 : entries.findIndex((entry) => entry.id === dragSource);
  const rangeExtractor = useCallback((range: Range) => {
    const indexes = defaultRangeExtractor(range);
    if (pinned < 0 || indexes.includes(pinned)) return indexes;
    return pinned < (indexes[0] ?? 0) ? [pinned, ...indexes] : [...indexes, pinned];
  }, [pinned]);
  const virtualizer = useVirtualizer({
    rangeExtractor,
    count: entries.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => rowH,
    overscan: 16,
    // The sticky headings are in the scroller's flow, over its first rows.
    scrollMargin: COL_HEADER_H,
    scrollPaddingStart: COL_HEADER_H,
    // The scrollbar along the bottom lies over the last row in view (--s-scrollbar-w).
    scrollPaddingEnd: 12,
  });
  useEffect(() => { virtualizer.measure(); }, [virtualizer, rowH]);

  /** Applies a click to the selection, whose rules count in rows. */
  const click = (index: number, modifier: ClickModifier) => {
    const entry = entries[index];
    if (!entry) return;
    const at = selection.cursor === null ? -1 : entries.findIndex((e) => e.id === selection.cursor);
    const cursor = at < 0 ? null : at;
    const state: SelectionState = { ids: selected, anchorIndex: cursor, cursorIndex: cursor };
    const range = modifier === "range" && cursor !== null
      ? entries.slice(Math.min(cursor, index), Math.max(cursor, index) + 1).map((e) => e.id)
      : undefined;
    const next = applyClick(state, { id: entry.id, index }, modifier, range);
    const to = cursorOf(next);
    setSelection({ ids: next.ids, cursor: to === null ? null : entries[to]?.id ?? null });
  };
  const select = useEventCallback((index: number, _id: string, event: React.MouseEvent) => click(index, pressModifier(event, MAC)));

  const remove = () => {
    if (picked.length === 0) return;
    actions.change({ kind: "remove", ids: picked.map((entry) => entry.id) });
    setSelection(NOTHING);
  };
  const play = useEventCallback((index: number) => {
    const entry = entries[index];
    if (entry) actions.play(entry.id);
  });
  const openMenu = useEventCallback((index: number, _row: RowDto, at: { x: number; y: number }) => {
    const entry = entries[index];
    if (entry && !selected.has(entry.id)) click(index, "none");
    setMenu(at);
  });

  const deletable = [...new Set(picked.map((entry) => entry.row.id).filter(inCollection))];
  const choose = (action: MenuAction) => {
    if (action === "remove") remove();
    else if (action === "deleteFiles") actions.deleteFiles(deletable);
    else if (action === "unplayed") actions.change({ kind: "unplayed", ids: picked.map((entry) => entry.id) });
    else actions.change({ kind: "clearPlayed" });
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === "Delete" || event.key === "Backspace") {
      event.preventDefault();
      remove();
    } else if (event.key === "Enter") {
      const first = picked[0];
      // On a star of the rating, Enter sets the rating.
      if (!first || (event.target instanceof Element && event.target.closest("button"))) return;
      event.preventDefault();
      actions.play(first.id);
    } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
      event.preventDefault();
      // The track list and the deck read the arrows from window; React's
      // stopPropagation stops the native event at the root, before window.
      event.stopPropagation();
      if (entries.length === 0) return;
      const step = event.key === "ArrowDown" ? 1 : -1;
      const cursor = entries.findIndex((entry) => entry.id === selection.cursor);
      const from = cursor >= 0 ? cursor : step > 0 ? -1 : entries.length;
      const index = Math.max(0, Math.min(entries.length - 1, from + step));
      click(index, "none");
      virtualizer.scrollToIndex(index);
    }
  };

  // Where a drop lands: before the row under the pointer, or after it on its
  // lower half; past the rows, at the end. Worked out from the pointer, since
  // the rows can scroll under one that stays put.
  const dropIndex = useEventCallback((clientY: number): number => {
    const top = rowsRef.current?.getBoundingClientRect().top ?? 0;
    return Math.max(0, Math.min(entries.length, Math.round((clientY - top) / rowH)));
  });
  const [autoscroll] = useState(() => createDragAutoscroll(
    () => {
      const scroller = scrollRef.current;
      if (!scroller) return null;
      const top = scroller.getBoundingClientRect().top;
      return { top: top + COL_HEADER_H, bottom: top + scroller.clientHeight };
    },
    (dy) => {
      const scroller = scrollRef.current;
      if (!scroller) return false;
      const before = scroller.scrollTop;
      scroller.scrollTop = before + dy;
      return scroller.scrollTop !== before;
    },
    (_x, y) => flushSync(() => setDropAt(dropIndex(y))),
  ));
  useEffect(() => () => autoscroll.stop(), [autoscroll]);

  const dragOver = (event: React.DragEvent) => {
    if (moving.current === null && !dragging) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = moving.current ? "move" : "copy";
    setDropAt(dropIndex(event.clientY));
    autoscroll.move(event.clientX, event.clientY);
  };
  const leaveDrop = () => {
    autoscroll.stop();
    setDropAt(null);
  };
  const drop = (event: React.DragEvent) => {
    const inside = moving.current;
    if (inside === null && !dragging) return;
    event.preventDefault();
    const at = dropIndex(event.clientY);
    leaveDrop();
    if (inside === null) {
      actions.dropTracks(at);
      return;
    }
    const ids = entries.filter((entry) => inside.has(entry.id)).map((entry) => entry.id);
    actions.change({ kind: "move", ids, at });
    // The moved rows stay selected, with the cursor on the first of them.
    setSelection({ ids: inside, cursor: ids[0] ?? null });
  };
  const startDrag = useEventCallback((_row: RowDto, index: number): boolean => {
    const entry = entries[index];
    if (entry) {
      moving.current = selected.has(entry.id) ? selected : new Set([entry.id]);
      setDragSource(entry.id);
      actions.dragEntry(entry.id);
    }
    return false;
  });
  const endDrag = useEventCallback(() => {
    moving.current = null;
    leaveDrop();
    setDragSource(null);
    actions.dragEntry(null);
  });

  const selectedPlayed = picked.some((entry) => entry.played);
  const anyPlayed = entries.some((entry) => entry.played);

  return (
    <>
      <div
        ref={scrollRef}
        className={`${table.scroll} ${styles.scroll}`}
        data-testid="queue-drop"
        style={{
          ["--cols" as string]: gridOf(columns),
          ["--table-w" as string]: `${totalWidthOf(columns)}px`,
          ...browseListVars(preferences.view, ROW_H),
          ["--s-row-height" as string]: `${rowH}px`,
          ["--s-preview-band-top" as string]: `${band.top}px`,
        }}
        // Chromium can decide a drop from `dragenter` alone, when the list has
        // just scrolled under a resting pointer.
        onDragEnter={dragOver}
        onDragOver={dragOver}
        onDragLeave={(event) => {
          if (!(event.relatedTarget instanceof Node && event.currentTarget.contains(event.relatedTarget))) leaveDrop();
        }}
        onDrop={drop}
      >
        <div role="grid" aria-label="Queue" aria-multiselectable="true" aria-rowcount={entries.length} tabIndex={0}
          className={styles.grid} onKeyDown={onKeyDown}>
          <QueueHeadings
            columns={columns} sort={sort} onMove={move} onResize={resize} onAutoSize={autoSize}
            onSort={(column) => {
              // Only the first click is `nextSort`'s: the queue has no order of its own to go back to.
              const descending = sort?.column === column ? !sort.descending : nextSort(NO_SORT, column).descending;
              actions.sort(column, descending);
            }}
            onMenu={setColumnMenu}
          />
          {/* A track can be called "Queue": its text is not the app's to translate. */}
          <div ref={rowsRef} className={table.inner} style={{ height: `${virtualizer.getTotalSize()}px` }} data-i18n-ignore>
            {virtualizer.getVirtualItems().map(({ index, start }) => {
              const entry = entries[index];
              const row = rows[index];
              if (!entry || !row) return null;
              return (
                <TrackRow
                  key={entry.id}
                  row={row}
                  index={index}
                  top={start - COL_HEADER_H}
                  columns={columns}
                  selected={selected.has(entry.id)}
                  played={entry.played}
                  loaded={onDeck.has(row.id)}
                  title={tip(entry.played ? "Played from the queue. Double-click to play it again." : "Double-click to play it on PLAYER 1.")}
                  onSelect={select}
                  onOpen={play}
                  onMenu={openMenu}
                  onDragStart={startDrag}
                  onDragEnd={endDrag}
                  nativeDrag={false}
                  dropEdge={dropAt === index ? "above" : dropAt === entries.length && index === entries.length - 1 ? "below" : null}
                  // The list takes the drops, also those from another list.
                  reorderable={false}
                  isLocalDrag={never}
                  onReorderOver={noop}
                  onReorderDrop={noop}
                  onRate={!readOnly && current.has(row.id) ? actions.rate : undefined}
                  onComment={undefined}
                  onEditField={undefined}
                  onEditColor={undefined}
                  onColorMenu={undefined}
                  clickToEdit={false}
                  keyChoices={null}
                  onOpenKeys={noop}
                  keyDisplay={browserKeyDisplay(preferences.view)}
                  trafficKey={null}
                  trafficReach={preferences.view.trafficLight}
                  previewCues={preferences.view.previewCueMarkers}
                  previewHeight={band.height}
                  tooltips={preferences.view.tooltips}
                  colorNames={colorNames}
                  locale={preferences.view.locale}
                  startupCache={false}
                />
              );
            })}
          </div>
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
            { label: "Remove from queue", action: picked.length > 0 ? "remove" as const : null },
            { label: "Mark as unplayed", action: selectedPlayed ? "unplayed" as const : null },
            { label: "Clear played marks", action: anyPlayed ? "clearPlayed" as const : null },
            SEPARATOR,
            { label: "Remove from Collection and Delete File", action: deletable.length > 0 && !readOnly ? "deleteFiles" as const : null },
          ]}
          onClose={() => setMenu(null)}
          onChoose={choose}
        />
      ) : null}
      {columnMenu ? (
        <ColumnMenu
          x={columnMenu.x}
          y={columnMenu.y}
          target={columnMenu.target}
          visible={columns.map((column) => column.key)}
          onToggle={toggle}
          onAutoSize={autoSize}
          onAutoSizeAll={autoSizeEvery}
          onSqueezeAll={() => squeeze(scrollRef.current?.clientWidth ?? 0)}
          onClose={() => setColumnMenu(null)}
        />
      ) : null}
    </>
  );
}

/**
 * The headings, with the track list's gestures: a drag moves a column, its
 * edge resizes it, a right-click opens the column menu. The gesture code
 * follows TrackTable's, which keeps its own so that upstream's changes to it
 * still merge.
 */
function QueueHeadings({ columns, sort, onMove, onResize, onAutoSize, onSort, onMenu }: {
  columns: readonly ColumnSpec[];
  sort: QueueState["sort"];
  onMove: (key: ColumnKey, to: number) => void;
  onResize: (key: ColumnKey, width: number) => void;
  onAutoSize: (key: ColumnKey) => void;
  onSort: (column: SortColumn) => void;
  onMenu: (at: { x: number; y: number; target: ColumnKey }) => void;
}) {
  const tip = useTooltip();
  const headRef = useRef<HTMLDivElement>(null);
  /** The copy of the heading being dragged, moved by its own style: no render per mouse move. */
  const ghostRef = useRef<HTMLDivElement>(null);
  const ghostLeft = useRef(0);
  const [dragKey, setDragKey] = useState<ColumnKey | null>(null);
  const resizing = useRef<{ key: ColumnKey; x: number; width: number } | null>(null);
  const reorder = useRef<{ key: ColumnKey; x: number; grab: number; moved: boolean } | null>(null);
  /** A drag ends in a click too; that one must not also sort. */
  const dragged = useRef(false);

  const onMouseMove = useEventCallback((event: MouseEvent) => {
    const edge = resizing.current;
    if (edge) {
      onResize(edge.key, edge.width + (event.clientX - edge.x));
      return;
    }
    const drag = reorder.current;
    const head = headRef.current;
    // A few pixels of slop, so a slightly imprecise click still sorts.
    if (!drag || !head || (!drag.moved && Math.abs(event.clientX - drag.x) < 5)) return;
    const at = columns.findIndex((column) => column.key === drag.key);
    if (at === -1) return;
    drag.moved = true;
    setDragKey(drag.key);
    const left = event.clientX - drag.grab;
    ghostLeft.current = Math.round(left - head.getBoundingClientRect().left);
    if (ghostRef.current) ghostRef.current.style.transform = `translateX(${ghostLeft.current}px)`;
    const spans = headingsOf(head).map((cell) => cell.getBoundingClientRect());
    const fixed = columns.filter((column) => column.fixed).length;
    const to = reorderTarget(spans, at, left, left + (columns[at]?.width ?? 0), fixed);
    if (to !== at) onMove(drag.key, to);
  });
  useEffect(() => {
    const onMouseUp = () => {
      resizing.current = null;
      if (reorder.current?.moved) dragged.current = true;
      reorder.current = null;
      setDragKey(null);
    };
    window.addEventListener("mousemove", onMouseMove);
    window.addEventListener("mouseup", onMouseUp);
    return () => {
      window.removeEventListener("mousemove", onMouseMove);
      window.removeEventListener("mouseup", onMouseUp);
    };
  }, [onMouseMove]);
  // The copy mounts on the move that starts the drag; it goes under the
  // pointer before it paints.
  useLayoutEffect(() => {
    if (dragKey !== null && ghostRef.current) ghostRef.current.style.transform = `translateX(${ghostLeft.current}px)`;
  }, [dragKey]);

  const headClass = (column: ColumnSpec) => (column.align === "right" ? `${table.headCell} ${table.right}` : table.headCell);
  const ghost = columns.find((column) => column.key === dragKey);
  return (
    <div className={table.colHead} role="row" ref={headRef}>
      {columns.map((column) => {
        const sorted = sort !== null && sort.column === column.key;
        const sorts = column.sortable && column.key !== "trackNo";
        return (
          <div
            key={column.key}
            className={headClass(column)}
            role="columnheader"
            data-sorted={sorted || undefined}
            data-dragging={dragKey === column.key || undefined}
            aria-sort={sorted ? (sort.descending ? "descending" : "ascending") : undefined}
            title={column.tooltip ?? (sorts
              ? tip("Click to put the unplayed tracks in this order; click again to reverse it. Played rows stay where they are.")
              : undefined)}
            onMouseDown={(event) => {
              if (event.button !== 0) return;
              dragged.current = false;
              if (column.fixed) return;
              const grab = event.clientX - event.currentTarget.getBoundingClientRect().left;
              reorder.current = { key: column.key, x: event.clientX, grab, moved: false };
            }}
            onClick={sorts ? () => {
              if (!dragged.current) onSort(column.key as SortColumn);
              dragged.current = false;
            } : undefined}
            onContextMenu={(event) => {
              event.preventDefault();
              onMenu({ x: event.clientX, y: event.clientY, target: column.key });
            }}
          >
            {column.label}
            {sorted ? (sort.descending ? <SortDownIcon className={table.sortArrow} /> : <SortUpIcon className={table.sortArrow} />) : null}
            {FIXED_WIDTH.includes(column.key) ? null : (
              <span
                className={table.grip}
                role="separator"
                aria-orientation="vertical"
                aria-label={`Resize ${column.label}`}
                onMouseDown={(event) => {
                  event.stopPropagation();
                  event.preventDefault();
                  resizing.current = { key: column.key, x: event.clientX, width: column.width };
                }}
                onClick={(event) => event.stopPropagation()}
                onDoubleClick={() => onAutoSize(column.key)}
              />
            )}
          </div>
        );
      })}
      {ghost ? (
        <div ref={ghostRef} className={`${headClass(ghost)} ${table.headGhost}`} style={{ width: `${ghost.width}px` }} aria-hidden>
          {ghost.label}
        </div>
      ) : null}
    </div>
  );
}
