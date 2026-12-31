/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { createMockBackend } from "@/ipc/backend-mock";
import type { Backend, DeckId, DeckTick, RowDto, Tick } from "@/ipc/types";
import type { QueueEntry } from "@/lib/playQueue";
import { registerDeck } from "@/lib/scripting";
import { DEFAULT_SESSION, type Session } from "@/lib/session";
import type { PlayerProps } from "@/views/player/Player";
import { App } from "./App";

interface Held {
  backend: Backend | null;
  players: Partial<Record<DeckId, PlayerProps>>;
}
const held = vi.hoisted((): Held => ({ backend: null, players: {} }));
vi.mock("@/ipc/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("@/ipc/client")>();
  // Modules that ask while they are imported get no answer.
  return { ...original, getBackend: () => (held.backend ? Promise.resolve(held.backend) : new Promise(() => {})) };
});
vi.mock("@/views/player/Player", () => ({
  Player: (props: PlayerProps) => {
    held.players[props.deck ?? "a"] = props;
    return null;
  },
}));
vi.mock("@/views/tree/TreeView", () => ({ TreeView: () => null }));
vi.mock("@/views/browser/TrackTable", async (importOriginal) => ({
  // The queue's rows are the track list's.
  ...await importOriginal<typeof import("@/views/browser/TrackTable")>(), TrackTable: () => null,
}));

const silent: DeckTick = {
  frames: 0, totalFrames: 1_000, generation: 0, playing: false, loaded: true, loadId: 1, tempo: 1,
  masterTempo: false, keyShift: 0, startInFrames: 0, loopInFrames: 0, loopOutFrames: 0, looping: false, ended: false,
};
const entry = (id: string): QueueEntry => ({
  id: `q-${id}`, played: false,
  row: {
    id, title: `Fixture ${id}`, trackNo: 1, artist: "", album: "", genre: "", label: "", comment: "",
    bpmX100: 12_000, key: "", durationSec: 40, rating: 0, analysed: 1, dateAdded: "", releaseDate: "",
    hotCues: [], artworkHue: 0, hasArtwork: false,
  } satisfies RowDto,
});

let host: HTMLDivElement;
let root: Root;
let backend: Backend;
let tickListeners: Set<(tick: Tick) => void>;

const player = (deck: DeckId) => held.players[deck]!;
const settle = (ms = 30) => act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); });
async function tick(a: Partial<DeckTick>, b: Partial<DeckTick> = {}) {
  await act(async () => {
    const now: Tick = {
      a: { ...silent, ...a }, b: { ...silent, ...b }, sampleRate: 1_000,
      peakLeft: 0, peakRight: 0, master: 1, reduction: 0, shiftsKey: true,
    };
    for (const listener of tickListeners) listener(now);
    await new Promise((resolve) => setTimeout(resolve, 30));
  });
}
async function mount(session: Partial<Session>) {
  localStorage.setItem("rbl.session", JSON.stringify({
    ...DEFAULT_SESSION, layout: "two", queueOpen: true, queue: [entry("100000"), entry("100001")], ...session,
  }));
  await act(async () => { root.render(<App />); await new Promise((resolve) => setTimeout(resolve, 50)); });
}
const queueRows = () => [...host.querySelectorAll<HTMLElement>('[role="grid"][aria-label="Queue"] [role="row"][aria-selected]')];
const queueRow = (id: string) =>
  queueRows().find((row) => row.textContent?.includes(`Fixture ${id}`))!;

/** The app's backend from here on, with the ticks `tick` sends. */
function takeBackend(next: Backend) {
  next.onDeckTick = (listener) => {
    tickListeners.add(listener);
    return () => { tickListeners.delete(listener); };
  };
  next.trackRows = (tracks) => Promise.resolve(tracks.map((id) => entry(id).row));
  backend = next;
  held.backend = next;
}

beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  // The queue draws the rows that fit its height.
  Object.defineProperty(HTMLElement.prototype, "offsetHeight", { configurable: true, get: () => 600 });
  Object.defineProperty(HTMLElement.prototype, "offsetWidth", { configurable: true, get: () => 1200 });
  tickListeners = new Set();
  takeBackend(createMockBackend({ trackCount: 4, latencyMs: 0 }));
  held.players = {};
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  Reflect.deleteProperty(HTMLElement.prototype, "offsetHeight");
  Reflect.deleteProperty(HTMLElement.prototype, "offsetWidth");
  host.remove();
  localStorage.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it("has at most one of Play Queue and AutoMix on, and locks BEAT SYNC on both decks", async () => {
  await mount({});
  const press = (button: "onAutomix" | "onPlayQueue") => act(() => { player("a")[button]?.(); });
  const state = () => [player("a").playQueue, player("a").automix, player("a").syncLocked, player("b").syncLocked];
  expect(state()).toEqual([false, false, false, false]);
  act(() => { player("b").onSyncToggle?.(); });
  expect(player("b").syncOn).toBe(true);
  press("onAutomix");
  expect(state()).toEqual([false, true, true, true]);
  expect(player("b").syncOn).toBe(false);
  press("onPlayQueue");
  expect(state()).toEqual([true, false, false, false]);
  press("onAutomix");
  expect(state()).toEqual([false, true, true, true]);
  press("onAutomix");
  expect(state()).toEqual([false, false, false, false]);
});

it("goes off with the second deck, and stays off when that comes back", async () => {
  await mount({ automix: true });
  expect(player("a").automix).toBe(true);
  const layout = (label: string) => {
    act(() => { host.querySelector<HTMLButtonElement>('button[aria-label="Layout"]')!.click(); });
    act(() => {
      [...host.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]')].find((item) => item.textContent === label)!.click();
    });
  };
  layout("1 PLAYER");
  expect(player("a")).toMatchObject({ automix: false, dual: false });
  layout("2 PLAYER");
  expect(player("a")).toMatchObject({ automix: false, dual: true });
  await settle();
});

it("leaves the end of deck 1's track to AutoMix, which uses deck 2", async () => {
  await mount({ automix: true });
  await tick({ playing: true });
  await tick({ ended: true, frames: 1_000 });
  expect(player("b").track?.id).toBe("100000");
  expect(player("a").track).toBeNull();
});

it("goes on with the queue on deck 1 at the end of its track with Play Queue", async () => {
  const togglePlay = vi.fn();
  const off = registerDeck("a", {
    track: () => held.players.a?.track?.id ?? null, idle: () => false, playing: () => false, error: () => null, togglePlay,
  });
  try {
    await mount({ playQueue: true });
    await tick({ playing: true });
    await tick({ ended: true, frames: 1_000 });
    expect(player("a").track?.id).toBe("100000");
    expect(player("b").track).toBeNull();
    // The wait for the deck ends here, not in the next test.
    await settle(150);
    expect(togglePlay).toHaveBeenCalledTimes(1);
  } finally {
    off();
  }
});

/** Deck 2 plays, and AutoMix has put the first queue row on deck 1. */
async function onDeckTwo() {
  const togglePlay = vi.fn();
  const off = registerDeck("a", {
    track: () => held.players.a?.track?.id ?? null, idle: () => false, playing: () => false, error: () => null, togglePlay,
  });
  await mount({ automix: true });
  await tick({}, { playing: true });
  expect(player("a").track?.id).toBe("100000");
  return { togglePlay, off };
}

it("loads a queue row dropped on deck 1 while deck 2 plays, without starting it", async () => {
  const { togglePlay, off } = await onDeckTwo();
  try {
    const drag = Object.assign(new Event("dragstart", { bubbles: true }), { dataTransfer: { setData: vi.fn(), setDragImage: vi.fn(), effectAllowed: "" } });
    act(() => { queueRow("100001").dispatchEvent(drag); });
    act(() => { player("a").onDropTrack?.(); });
    await settle(150);
    await tick({}, { playing: true });
    expect(player("a").track?.id).toBe("100001");
    expect(togglePlay).not.toHaveBeenCalled();
    expect(queueRow("100001").dataset.played).toBeUndefined();
  } finally {
    off();
  }
});

it("lets a double-clicked queue row be heard: deck 1 starts, the crossfader comes along and deck 2 stops", async () => {
  const { togglePlay, off } = await onDeckTwo();
  const setCrossfade = vi.spyOn(backend, "setCrossfade");
  const deckPause = vi.spyOn(backend, "deckPause");
  try {
    act(() => { queueRow("100001").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
    // The first one draws the new track, which the wait for the deck then sees.
    await settle();
    await settle(150);
    expect(player("a").track?.id).toBe("100001");
    expect(togglePlay).toHaveBeenCalledTimes(1);
    expect(setCrossfade).toHaveBeenLastCalledWith(0);
    expect(deckPause).toHaveBeenLastCalledWith("b");
    expect(queueRow("100001").dataset.played).toBeDefined();
  } finally {
    off();
  }
});

/** A library that can be written to, whose deletions are only noted down. */
function writableLibrary(extra: string[] = []) {
  localStorage.setItem("rbl.preferences", JSON.stringify({ advanced: { protectLibrary: false }, analysis: { auto: false } }));
  takeBackend(createMockBackend({ trackCount: 4, latencyMs: 0, writable: true }));
  return vi.spyOn(backend.edits, "removeFromCollectionAndDeleteFiles")
    .mockResolvedValue({ generation: 1, removed: 1 + extra.length, extra, deleted: ["C:/Fixture.mp3"], failed: [] });
}
function deleteWithFile(id: string) {
  act(() => { queueRow(id).dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0 })); });
  act(() => { queueRow(id).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })); });
  act(() => {
    [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')]
      .find((item) => item.textContent === "Remove from Collection and Delete File")!.click();
  });
}

it("deletes a queued track's file once confirmed: its deck stops at once and the next one plays", async () => {
  let playingId: string | null = null;
  const track = () => held.players.a?.track?.id ?? null;
  const playing = () => playingId !== null && playingId === track();
  const off = registerDeck("a", {
    track, idle: () => track() === null, playing, error: () => null, togglePlay: () => { playingId = playing() ? null : track(); },
  });
  const removed = writableLibrary();
  const confirm = vi.spyOn(backend, "confirm").mockResolvedValue(false);
  try {
    await mount({});
    act(() => { queueRow("100000").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
    await settle();
    await settle(150);
    expect(playingId).toBe("100000");
    // Not confirmed: nothing changes.
    deleteWithFile("100000");
    await settle();
    expect(confirm).toHaveBeenCalledTimes(1);
    expect(player("a").track?.id).toBe("100000");
    expect(queueRow("100000")).toBeDefined();
    expect(removed).not.toHaveBeenCalled();
    confirm.mockResolvedValue(true);
    deleteWithFile("100000");
    await settle();
    await settle(150);
    expect(queueRow("100000")).toBeUndefined();
    expect(removed).toHaveBeenCalledWith(["100000"]);
    expect(player("a").track?.id).toBe("100001");
    expect(playingId).toBe("100001");
    expect(queueRow("100001").dataset.played).toBeDefined();
  } finally {
    off();
  }
});

it("stops a deleted track in FULL BROWSER too, where no player is drawn", async () => {
  // The other queued track uses the same file.
  writableLibrary(["100001"]);
  vi.spyOn(backend, "confirm").mockResolvedValue(true);
  const deckUnload = vi.spyOn(backend, "deckUnload");
  // The player goes away with the layout, and its controls with it.
  const off = registerDeck("a", {
    track: () => held.players.a?.track?.id ?? null, idle: () => false, playing: () => false, error: () => null, togglePlay: vi.fn(),
  });
  try {
    await mount({});
    act(() => { queueRow("100000").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
    await settle();
    await settle(150);
  } finally {
    off();
  }
  act(() => { host.querySelector<HTMLButtonElement>('button[aria-label="Layout"]')!.click(); });
  act(() => {
    [...host.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]')].find((item) => item.textContent === "FULL BROWSER")!.click();
  });
  deleteWithFile("100000");
  await settle(150);
  expect(deckUnload).toHaveBeenCalledWith("a");
  expect(queueRows()).toHaveLength(0);
});

it("keeps the flow going: three fitting tracks whenever fewer than five are unplayed, while a deck plays", async () => {
  let made = 0;
  const flowTracks = vi.spyOn(backend, "flowTracks").mockImplementation((_seeds, _exclude, count) =>
    Promise.resolve(Array.from({ length: count }, () => entry(String(200_000 + made++)).row)));
  await mount({ keepFlow: true });
  const listed = () => queueRows().length;
  await tick({ playing: false });
  expect(flowTracks).not.toHaveBeenCalled();
  await tick({ playing: true });
  expect(flowTracks).toHaveBeenCalledTimes(1);
  expect(flowTracks).toHaveBeenLastCalledWith(["100000", "100001"], ["100000", "100001"], 3);
  expect(listed()).toBe(5);
  // Five are left: nothing more until one of them is played.
  await tick({ playing: true, frames: 10 });
  expect(flowTracks).toHaveBeenCalledTimes(1);
  // One row taken out leaves four.
  act(() => { queueRow("100000").dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0 })); });
  act(() => { host.querySelector('[role="grid"][aria-label="Queue"]')!.dispatchEvent(new KeyboardEvent("keydown", { key: "Delete", bubbles: true })); });
  await settle();
  expect(flowTracks).toHaveBeenCalledTimes(2);
  expect(listed()).toBe(7);
});
