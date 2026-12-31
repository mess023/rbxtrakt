/**
 * The Queue as a window of its own.
 *
 * The shell opens it at `index.html#queue`. It draws the same panel as the
 * main window, from the state the main window sends, and has the main window
 * do everything: the queue, the decks and the messages stay there.
 *
 * A drag between two windows ends in one and is dropped in the other, and
 * which of the two is heard of first is not certain. So the end of a drag
 * counts a moment later here, both ways.
 */
import { useEffect, useMemo, useRef, useState } from "react";

import { getBackend } from "@/ipc/client";
import { connectQueue, loadQueuePinned, saveQueuePinned } from "@/lib/queueBridge";
import type { QueueActions, QueueState } from "@/lib/queueShell";
import { detectPlatform } from "@/lib/shortcuts";
import { startWindowDrag } from "@/lib/windowDrag";
import { useShowWindowWhenReady } from "@/lib/windowReady";
import { onPreviewError } from "@/store/usePreview";
import { PreferencesProvider, usePreferencesStore } from "@/store/usePreferences";
import { QueuePanel } from "@/views/browser/QueuePanel";
import styles from "./QueueWindow.module.css";

const DRAG_LINGER_MS = 500;
const MAC = detectPlatform().mac;

export function QueueWindow() {
  const store = usePreferencesStore();
  const [state, setState] = useState<QueueState | null>(null);
  const [remote, setRemote] = useState<QueueActions | null>(null);
  const [pinned, setPinned] = useState(loadQueuePinned);
  useShowWindowWhenReady(state !== null);

  useEffect(() => {
    const link = connectQueue(setState, () => { void getBackend().then((backend) => backend.closeWindow()); });
    setRemote(link.actions);
    const stop = onPreviewError((message) => link.actions.refuse(message));
    return () => { stop(); link.close(); };
  }, []);

  // Each opened window starts unpinned.
  useEffect(() => {
    void getBackend().then((backend) => backend.pinQueueWindow(pinned)).catch(() => undefined);
  }, [pinned]);

  // A file from the desktop has no place here; without this the webview would
  // leave the page to open it.
  useEffect(() => {
    const refuseFiles = (event: DragEvent) => {
      if (event.defaultPrevented || !event.dataTransfer?.types.includes("Files")) return;
      event.preventDefault();
      event.dataTransfer.dropEffect = "none";
    };
    document.addEventListener("dragover", refuseFiles);
    document.addEventListener("drop", refuseFiles);
    return () => {
      document.removeEventListener("dragover", refuseFiles);
      document.removeEventListener("drop", refuseFiles);
    };
  }, []);

  // A track dragged from the main window can still be dropped here.
  const dragging = state?.dragging ?? false;
  const [lingers, setLingers] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setLingers(dragging), dragging ? 0 : DRAG_LINGER_MS);
    return () => clearTimeout(timer);
  }, [dragging]);

  // A row dragged from here can still be dropped on PLAYER 1.
  const dragEnd = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const actions = useMemo<QueueActions | null>(() => remote && {
    ...remote,
    dragEntry: (id) => {
      clearTimeout(dragEnd.current);
      if (id === null) dragEnd.current = setTimeout(() => remote.dragEntry(null), DRAG_LINGER_MS);
      else remote.dragEntry(id);
    },
  }, [remote]);

  return (
    <PreferencesProvider value={store}>
      <main className={styles.window}>
        {/* macOS draws only the window's buttons, over the page's own title. */}
        {MAC ? <div className={styles.title} onMouseDown={startWindowDrag}>Queue</div> : null}
        {state && actions ? (
          <QueuePanel
            {...state}
            dragging={dragging || lingers}
            actions={actions}
            detached
            // Closing it is what puts the panel back in the main window.
            onDetach={() => { void getBackend().then((backend) => backend.closeQueueWindow()); }}
            pinned={pinned}
            onPin={() => { setPinned(!pinned); saveQueuePinned(!pinned); }}
          />
        ) : null}
      </main>
    </PreferencesProvider>
  );
}
