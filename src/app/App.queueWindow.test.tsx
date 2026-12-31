/** @vitest-environment jsdom */
import { act, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi, type Mock } from "vitest";

import { createMockBackend } from "@/ipc/backend-mock";
import type { Backend, DeckId, RowDto } from "@/ipc/types";
import type { QueueEntry } from "@/lib/playQueue";
import { connectQueue } from "@/lib/queueBridge";
import type { QueueState } from "@/lib/queueShell";
import { DEFAULT_SESSION, loadSession, type Session } from "@/lib/session";
import type { QueuePanelProps } from "@/views/browser/QueuePanel";
import type { TrackDrag, TrackTable } from "@/views/browser/TrackTable";
import type { PlayerProps } from "@/views/player/Player";
import { App } from "./App";

interface Held {
  backend: Backend | null;
  players: Partial<Record<DeckId, PlayerProps>>;
  /** The docked panel's props, or null while it is not drawn. */
  panel: QueuePanelProps | null;
  table: ComponentProps<typeof TrackTable> | null;
}
const held = vi.hoisted((): Held => ({ backend: null, players: {}, panel: null, table: null }));
vi.mock("@/ipc/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("@/ipc/client")>();
  return {
    ...original,
    // Modules that ask while they are imported get no answer.
    getBackend: () => (held.backend ? Promise.resolve(held.backend) : new Promise(() => {})),
  };
});
vi.mock("@/views/player/Player", () => ({
  Player: (props: PlayerProps) => { held.players[props.deck ?? "a"] = props; return null; },
}));
vi.mock("@/views/tree/TreeView", () => ({ TreeView: () => null }));
vi.mock("@/views/browser/TrackTable", () => ({
  TrackTable: (props: ComponentProps<typeof TrackTable>) => { held.table = props; return null; },
}));
vi.mock("@/views/browser/QueuePanel", () => ({
  QueuePanel: (props: QueuePanelProps) => { held.panel = props; return <div data-testid="docked-queue" />; },
}));

const row = (id: string): RowDto => ({
  id, title: `Fixture ${id}`, trackNo: 1, artist: "", album: "", genre: "", label: "", comment: "",
  bpmX100: 12_000, key: "", durationSec: 40, rating: 0, analysed: 1, dateAdded: "", releaseDate: "",
  hotCues: [], artworkHue: 0, hasArtwork: false,
});
const entry = (id: string, played = false): QueueEntry => ({ id: `q-${id}`, played, row: row(id) });

let host: HTMLDivElement;
let root: Root;
let backend: Backend;
let windowClosed: () => void;
let openQueueWindow: Mock<() => Promise<boolean>>;
let links: { close: () => void }[];

const settle = (ms = 40) => act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); });
async function mount(session: Partial<Session> = {}) {
  localStorage.setItem("rbl.session", JSON.stringify({
    ...DEFAULT_SESSION, layout: "two", queueOpen: true, queue: [entry("100000"), entry("100001"), entry("100002")], ...session,
  }));
  await act(async () => { root.render(<App />); await new Promise((resolve) => setTimeout(resolve, 80)); });
}
/** What the Queue's own window does: it draws the last state, and posts actions. */
function queueWindow() {
  const seen: { state: QueueState | null } = { state: null };
  const link = connectQueue((state) => { seen.state = state; }, vi.fn());
  links.push(link);
  return { actions: link.actions, state: () => seen.state!, ids: () => seen.state!.entries.map((e) => e.row.id) };
}
const docked = () => host.querySelector('[data-testid="docked-queue"]') !== null;
const queueBox = () => host.querySelector<HTMLButtonElement>('[role="toolbar"] button[aria-label="Queue"]')!;
const status = () => host.textContent;
const player = () => held.players.a!;
async function detach() {
  act(() => held.panel!.onDetach());
  await settle();
  const queue = queueWindow();
  await settle();
  return queue;
}

beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  localStorage.setItem("rbl.preferences", JSON.stringify({ advanced: { protectLibrary: false }, analysis: { auto: false } }));
  openQueueWindow = vi.fn(() => Promise.resolve(true));
  windowClosed = () => undefined;
  backend = createMockBackend({ trackCount: 6, latencyMs: 0, writable: true });
  backend.openQueueWindow = openQueueWindow;
  backend.onQueueWindowClosed = (listener) => { windowClosed = listener; return () => undefined; };
  Object.assign(held, { backend, players: {}, panel: null, table: null });
  links = [];
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  for (const link of links) link.close();
  host.remove();
  localStorage.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it("detaches the Queue, brings its window to the front from the Queue box, and docks it when that closes", async () => {
  await mount();
  expect(docked()).toBe(true);
  const previewStop = vi.spyOn(backend, "previewStop");
  const queue = await detach();
  // The Stop button of a preview goes with the panel.
  expect(previewStop).toHaveBeenCalledTimes(1);
  expect(docked()).toBe(false);
  expect(queueBox().getAttribute("aria-pressed")).toBe("true");
  expect(queue.ids()).toEqual(["100000", "100001", "100002"]);
  expect(loadSession()).toMatchObject({ queueOpen: false, queueDetached: true });
  act(() => queueBox().click());
  await settle();
  expect(openQueueWindow).toHaveBeenCalledTimes(2);
  expect(docked()).toBe(false);
  act(() => windowClosed());
  await settle();
  expect(previewStop).toHaveBeenCalledTimes(2);
  expect(docked()).toBe(true);
  expect(loadSession()).toMatchObject({ queueOpen: true, queueDetached: false });
});

it("opens the window again at the next start", async () => {
  await mount({ queueOpen: false, queueDetached: true });
  expect(openQueueWindow).toHaveBeenCalledTimes(1);
  expect(docked()).toBe(false);
  const queue = queueWindow();
  await settle();
  expect(queue.ids()).toHaveLength(3);
});

it.each([
  ["is refused", () => Promise.reject(new Error("the Queue window could not open: no")), "the Queue window could not open: no"],
  ["does not exist", () => Promise.resolve(false), "The Queue can only have a window of its own in the desktop app."],
])("stays docked and says why when the window %s", async (_case, open, reason) => {
  openQueueWindow.mockImplementation(open);
  await mount({ queueOpen: false, queueDetached: true });
  expect(docked()).toBe(true);
  expect(status()).toContain(reason);
  act(() => held.panel!.onDetach());
  await settle();
  expect(docked()).toBe(true);
  expect(loadSession().queueDetached).toBe(false);
});

it("does what the window asks for", async () => {
  await mount();
  // Not written yet: the window shows it all the same.
  const setTrackRating = vi.spyOn(backend.edits, "setTrackRating").mockReturnValue(new Promise(() => {}));
  const queue = await detach();
  queue.actions.change({ kind: "move", ids: ["q-100000"], at: 3 });
  queue.actions.toggleKeepFlow();
  queue.actions.rate("100001", 4);
  await settle();
  expect(queue.ids()).toEqual(["100001", "100002", "100000"]);
  expect(queue.state().keepFlow).toBe(true);
  expect(setTrackRating).toHaveBeenCalledWith(["100001"], 4);
  expect(queue.state().pending.get("100001")).toEqual({ rating: 4 });
  queue.actions.play("q-100002");
  await settle();
  expect(player().track?.id).toBe("100002");
  expect(queue.state().entries.map((e) => e.played)).toEqual([false, true, false]);
  expect(queue.state().loaded).toEqual(["100002"]);
});

it("sorts the unplayed tracks, and shows the column until the order changes", async () => {
  localStorage.setItem("rbl.preferences", JSON.stringify({ view: { keySort: "musical" }, analysis: { auto: false } }));
  await mount({ queue: [entry("100000"), entry("100003", true), entry("100001"), entry("100002")] });
  const sortTracks = vi.spyOn(backend, "sortTracks").mockResolvedValue(["100002", "100001", "100000"]);
  const queue = await detach();
  queue.actions.sort("key", true);
  await settle();
  expect(sortTracks).toHaveBeenCalledWith(["100000", "100001", "100002"], "keyCamelot", true);
  expect(queue.ids()).toEqual(["100002", "100003", "100001", "100000"]);
  expect(queue.state().sort).toEqual({ column: "key", descending: true });
  queue.actions.play("q-100002");
  await settle();
  expect(queue.state().sort).toEqual({ column: "key", descending: true });
  queue.actions.change({ kind: "move", ids: ["q-100000"], at: 0 });
  await settle();
  expect(queue.state().sort).toBeNull();
});

it("leaves a queue alone that was put in another order while the sort was looked up", async () => {
  await mount();
  let answer: (ids: string[]) => void = () => undefined;
  vi.spyOn(backend, "sortTracks").mockImplementation(() => new Promise((resolve) => { answer = resolve; }));
  act(() => held.panel!.actions.sort("bpm", false));
  await settle();
  act(() => held.panel!.actions.change({ kind: "move", ids: ["q-100000"], at: 3 }));
  await act(async () => { answer(["100002", "100001", "100000"]); await Promise.resolve(); });
  await settle();
  expect(held.panel!.entries.map((e) => e.row.id)).toEqual(["100001", "100002", "100000"]);
  expect(held.panel!.sort).toBeNull();
});

it("lands a track drag in the window at the place shown, also when the drag's end is heard of first", async () => {
  await mount();
  const queue = await detach();
  const drag = { row: row("100004"), ids: ["100004"], sourceKind: "collection" } as unknown as TrackDrag;
  const drags = (next: TrackDrag | null, ended?: TrackDrag) => act(() => held.table!.onDragTracks?.(next, ended));
  drags(drag);
  await settle();
  expect(queue.state().dragging).toBe(true);
  queue.actions.dropTracks(1);
  await settle();
  drags(null, drag);
  expect(queue.ids()).toEqual(["100000", "100004", "100001", "100002"]);
  drags(drag);
  drags(null, drag);
  await settle();
  expect(queue.state().dragging).toBe(false);
  queue.actions.dropTracks(4);
  // One drop per drag.
  queue.actions.dropTracks(0);
  await settle();
  expect(queue.ids()).toEqual(["100000", "100004", "100001", "100002", "100004"]);
});

it("plays a row dragged from the window onto PLAYER 1, and forgets one that is let go", async () => {
  await mount();
  const queue = await detach();
  queue.actions.dragEntry("q-100001");
  await settle();
  expect(player().dragging).toBe(true);
  act(() => player().onDropTrack?.());
  await settle();
  expect(player().track?.id).toBe("100001");
  expect(player().dragging).toBe(false);
  queue.actions.dragEntry("q-100002");
  queue.actions.dragEntry(null);
  await settle();
  expect(player().dragging).toBe(false);
  // The window closes halfway a drag, whose end nobody hears of.
  queue.actions.dragEntry("q-100002");
  await settle();
  act(() => windowClosed());
  expect(player().dragging).toBe(false);
});

it("brings the main window to the front to ask before it deletes a file for the window", async () => {
  await mount();
  const calls: string[] = [];
  vi.spyOn(backend, "focusMainWindow").mockImplementation(() => { calls.push("focus"); return Promise.resolve(); });
  vi.spyOn(backend, "confirm").mockImplementation(() => { calls.push("confirm"); return Promise.resolve(true); });
  vi.spyOn(backend.edits, "removeFromCollectionAndDeleteFiles")
    .mockResolvedValue({ generation: 1, removed: 1, extra: [], deleted: ["C:/Fixture.mp3"], failed: [] });
  const queue = await detach();
  queue.actions.deleteFiles(["100001"]);
  await settle(100);
  expect(calls).toEqual(["focus", "confirm"]);
  expect(queue.ids()).toEqual(["100000", "100002"]);
});
