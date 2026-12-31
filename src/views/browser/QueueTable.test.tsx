/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from "vitest";

import { createMockBackend } from "@/ipc/backend-mock";
import { __setBackend } from "@/ipc/client";
import type { Backend, RowDto } from "@/ipc/types";
import type { QueueEntry } from "@/lib/playQueue";
import type { QueueActions } from "@/lib/queueShell";
import { columnStorageKey } from "@/store/useColumns";
import { QueueTable, type QueueTableProps } from "./QueueTable";

let host: HTMLDivElement;
let root: Root;
let backend: Backend;
let trackRows: MockInstance<Backend["trackRows"]>;
const actions = {
  change: vi.fn(), sort: vi.fn(), dropTracks: vi.fn(), play: vi.fn(), dragEntry: vi.fn(),
  toggleKeepFlow: vi.fn(), save: vi.fn(), deleteFiles: vi.fn(), rate: vi.fn(), refuse: vi.fn(),
} satisfies QueueActions;

/** What the library answers `trackRows` with, by track id. */
let library: Record<string, Partial<RowDto>>;
const row = (id: string, more: Partial<RowDto> = {}) => ({ id, title: `Old ${id}`, artist: "", rating: 0, ...more }) as RowDto;
const entry = (id: string, trackId: string, played = false): QueueEntry => ({ id, row: row(trackId), played });

beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  localStorage.clear();
  library = { 1: { title: "New 1", rating: 3 }, 2: { title: "New 2" } };
  backend = createMockBackend({ trackCount: 1, latencyMs: 0 });
  trackRows = vi.spyOn(backend, "trackRows").mockImplementation((ids) =>
    Promise.resolve(ids.map((id) => (library[id] ? { ...row(id), ...library[id] } : null))));
  __setBackend(backend);
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(600);
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(400);
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  __setBackend(null);
  vi.restoreAllMocks();
  Object.values(actions).forEach((spy) => spy.mockReset());
});

let entries: QueueEntry[];
beforeEach(() => { entries = [entry("a", "1"), entry("b", "2", true), entry("c", "1")]; });
async function render(extra: Partial<QueueTableProps> = {}) {
  await act(async () => {
    root.render(<QueueTable entries={entries} dragging={false} readOnly={false} libraryGeneration={0} pending={pending} loaded={[]} sort={null}
      actions={actions} {...extra} />);
    await new Promise((resolve) => setTimeout(resolve, 10));
  });
}
const rows = () => [...host.querySelectorAll<HTMLElement>('[role="row"][aria-selected]')];
const cells = (column: string) => rows().map((r) => r.querySelector(`[data-col="${column}"]`)?.textContent);
const heading = (label: string) => [...host.querySelectorAll<HTMLElement>('[role="columnheader"]')].find((h) => h.textContent === label)!;
const headings = () => [...host.querySelectorAll('[role="columnheader"]')].map((h) => h.textContent);
const mouse = (target: EventTarget, type: string, init: MouseEventInit = {}) =>
  act(() => { target.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, ...init })); });
const menuItem = (label: string) => [...document.querySelectorAll<HTMLElement>('[role^="menuitem"]')].find((item) => item.textContent === label)!;
const press = (key: string) =>
  act(() => { host.querySelector('[role="grid"]')!.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })); });
const drag = (target: Element, type: string, clientY = 0) => act(() => {
  target.dispatchEvent(Object.assign(new Event(type, { bubbles: true, cancelable: true }), {
    clientX: 0, clientY, dataTransfer: { setData: vi.fn(), setDragImage: vi.fn(), effectAllowed: "", dropEffect: "" },
  }));
});
const scroller = () => host.querySelector<HTMLElement>('[data-testid="queue-drop"]')!;
const requests = () => trackRows.mock.calls;

const pending: QueueTableProps["pending"] = new Map();

describe("QueueTable columns", () => {
  it("opens with a narrow layout of its own, and keeps a change to it after a restart", async () => {
    await render();
    expect(headings()).toEqual(["#", "Track Title", "Artist", "BPM", "Key", "Rating"]);
    mouse(heading("BPM"), "contextmenu");
    const item = (label: string) => [...document.querySelectorAll<HTMLElement>('[role^="menuitem"]')].find((b) => b.textContent?.endsWith(label))!;
    mouse(item("Artwork"), "click");
    mouse(item("Artist"), "click");
    const changed = ["#", "Artwork", "Track Title", "BPM", "Key", "Rating"];
    expect(headings()).toEqual(changed);
    act(() => root.unmount());
    root = createRoot(host);
    await render();
    expect(headings()).toEqual(changed);
    expect(localStorage.getItem(columnStorageKey("collection"))).toBeNull();
  });

  it("resizes a column by its edge, and gives it back its own width on a double-click there", async () => {
    await render();
    const width = () => host.querySelector<HTMLElement>('[data-testid="queue-drop"]')!.style.getPropertyValue("--cols").split(" ")[1];
    const grip = heading("Track Title").querySelector('[role="separator"]')!;
    expect(width()).toBe("110px");
    mouse(grip, "mousedown", { clientX: 100 });
    mouse(window, "mousemove", { clientX: 150 });
    mouse(window, "mouseup");
    expect(width()).toBe("160px");
    mouse(grip, "dblclick");
    expect(width()).toBe("387px");
    mouse(heading("Track Title"), "contextmenu");
    mouse(menuItem("Auto-size all columns"), "click");
    expect(width()).toBe("110px");
    expect(actions.sort).not.toHaveBeenCalled();
  });

  it("moves a column by its heading, without sorting by it", async () => {
    // Headings side by side at their widths: jsdom lays nothing out.
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      const at = this.getAttribute("role") === "columnheader" ? [...this.parentElement!.children].indexOf(this) : 0;
      return { left: at * 100, right: at * 100 + 100, top: 0, bottom: 24, width: 100, height: 24 } as DOMRect;
    });
    await render();
    const artist = heading("Artist");
    mouse(artist, "mousedown", { clientX: 210 });
    mouse(window, "mousemove", { clientX: 100 });
    mouse(window, "mouseup");
    mouse(artist, "click");
    expect(headings().slice(0, 3)).toEqual(["#", "Artist", "Track Title"]);
    expect(actions.sort).not.toHaveBeenCalled();
    mouse(artist, "mousedown", { clientX: 110 });
    mouse(artist, "click");
    expect(actions.sort).toHaveBeenCalledWith("artist", false);
  });

  it("sorts the queue by a heading, the other way on the next click, and never by #", async () => {
    await render();
    mouse(heading("BPM"), "click");
    expect(actions.sort).toHaveBeenLastCalledWith("bpm", false);
    expect(heading("BPM").querySelector("svg")).toBeNull();
    await render({ sort: { column: "bpm", descending: false } });
    expect(heading("BPM").getAttribute("aria-sort")).toBe("ascending");
    expect(heading("BPM").querySelector("svg")).not.toBeNull();
    mouse(heading("BPM"), "click");
    expect(actions.sort).toHaveBeenLastCalledWith("bpm", true);
    await render({ sort: { column: "bpm", descending: true } });
    mouse(heading("BPM"), "click");
    expect(actions.sort).toHaveBeenLastCalledWith("bpm", false);
    mouse(heading("Key"), "click");
    expect(actions.sort).toHaveBeenLastCalledWith("key", false);
    mouse(heading("#"), "click");
    expect(actions.sort).toHaveBeenCalledTimes(4);
  });
});

describe("QueueTable rows", () => {
  it("shows the place in the queue and the library's current data, and the snapshot of a track it does not hold", async () => {
    entries.push(entry("d", "9"), entry("e", "file:C:/loose.mp3"));
    await render();
    expect(cells("trackNo")).toEqual(["1", "2", "3", "4", "5"]);
    expect(cells("title")).toEqual(["New 1", "New 2", "New 1", "Old 9", "Old file:C:/loose.mp3"]);
    expect(requests()).toEqual([[["1", "2", "9"], []]]);
  });

  it("asks again when the library or the extra columns change, not when the order or the marks do", async () => {
    await render();
    await render({ entries: [entry("c", "1", true), entry("b", "2"), entry("a", "1")] });
    expect(requests()).toHaveLength(1);
    library["1"] = { title: "Newer 1" };
    await render({ libraryGeneration: 1 });
    expect(cells("title")[0]).toBe("Newer 1");
    localStorage.setItem(columnStorageKey("queue"), JSON.stringify({ order: ["title", "myTag"], widths: {} }));
    act(() => root.unmount());
    root = createRoot(host);
    await render();
    expect(requests().at(-1)).toEqual([["1", "2"], ["myTag"]]);
  });

  it("drops the answer to an older question", async () => {
    let late!: (rows: (RowDto | null)[]) => void;
    trackRows.mockImplementationOnce(() => new Promise((resolve) => { late = resolve; }));
    await render();
    expect(cells("title")[0]).toBe("Old 1");
    await render({ libraryGeneration: 1 });
    await act(async () => { late([row("1", { title: "Stale" }), null]); await Promise.resolve(); });
    expect(cells("title")[0]).toBe("New 1");
  });

  it("reads the rows once the library is ready, when it was not yet", async () => {
    let ready!: () => void;
    vi.spyOn(backend, "onLibraryReady").mockImplementation((listener) => { ready = listener; return () => {}; });
    trackRows.mockRejectedValueOnce(new Error("loading")).mockRejectedValueOnce(new Error("loading"));
    await render();
    expect(cells("title")[0]).toBe("Old 1");
    await act(async () => { ready(); await new Promise((resolve) => setTimeout(resolve, 5)); });
    expect(cells("title")[0]).toBe("New 1");
  });

  it("selects one copy of a track that is queued twice, and keeps it selected when the order changes", async () => {
    await render();
    mouse(rows()[2]!, "mousedown");
    const picked = () => rows().map((r) => r.getAttribute("aria-selected"));
    expect(picked()).toEqual(["false", "false", "true"]);
    await render({ entries: [entries[2]!, entries[0]!, entries[1]!] });
    expect(picked()).toEqual(["true", "false", "false"]);
    // A range runs from where that row is now.
    mouse(rows()[1]!, "mousedown", { shiftKey: true });
    expect(picked()).toEqual(["true", "true", "false"]);
  });

  it("sets a rating, but not on a track outside the library or in a read-only one", async () => {
    entries.push(entry("d", "9"));
    await render();
    const stars = (at: number) => [...rows()[at]!.querySelectorAll<HTMLButtonElement>('[role="radio"]')];
    expect(stars(0)[2]!.getAttribute("aria-checked")).toBe("true");
    mouse(stars(0)[3]!, "click");
    expect(actions.rate).toHaveBeenCalledWith("1", 4);
    expect(stars(3)).toHaveLength(0);
    // Before the library has it: on every row of the track.
    await render({ pending: new Map([["1", { rating: 4 }]]) });
    expect([0, 2].map((at) => stars(at)[3]!.getAttribute("aria-checked"))).toEqual(["true", "true"]);
    await render({ readOnly: true });
    expect(stars(0)).toHaveLength(0);
  });

  it("keeps a new rating shown while the library's rows are read again", async () => {
    const star = () => rows()[0]!.querySelector('[role="radio"][aria-checked="true"]')?.getAttribute("aria-label");
    await render();
    const old = star();
    await render({ pending: new Map([["1", { rating: 5 }]]) });
    const rated = star();
    expect(rated).not.toBe(old);
    // The shell drops the edit as the library changes; the rows come later.
    let answer!: (rows: (RowDto | null)[]) => void;
    trackRows.mockImplementationOnce(() => new Promise((resolve) => { answer = resolve; }));
    await render({ libraryGeneration: 1 });
    expect(star()).toBe(rated);
    await act(async () => { answer([row("1", { rating: 3 }), null]); await Promise.resolve(); });
    expect(star()).toBe(old);
  });

  it("reads the rows again when a cue of a queued track changes", async () => {
    let cueChanged!: (track: string) => void;
    vi.spyOn(backend, "onCuesChanged").mockImplementation((listener) => { cueChanged = listener as typeof cueChanged; return () => {}; });
    await render();
    act(() => cueChanged("9"));
    expect(requests()).toHaveLength(1);
    library["1"] = { title: "Newer 1" };
    await act(async () => { cueChanged("1"); await Promise.resolve(); });
    expect(cells("title")[0]).toBe("Newer 1");
  });

  it("plays the selected row with Enter, and marks a right-clicked one as unplayed", async () => {
    await render();
    mouse(rows()[2]!, "mousedown");
    press("Enter");
    expect(actions.play).toHaveBeenCalledExactlyOnceWith("c");
    mouse(rows()[1]!, "contextmenu");
    expect(rows().map((r) => r.getAttribute("aria-selected"))).toEqual(["false", "true", "false"]);
    mouse(menuItem("Mark as unplayed"), "click");
    expect(actions.change).toHaveBeenCalledExactlyOnceWith({ kind: "unplayed", ids: ["b"] });
  });

  it("scrolls while a row is dragged to the edge, and keeps that row until it is let go", async () => {
    vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(600);
    entries = Array.from({ length: 300 }, (_, at) => entry(`e${at}`, String(at + 10)));
    await render();
    const source = rows()[0]!;
    drag(source, "dragstart");
    drag(scroller(), "dragover", 590);
    expect(scroller().scrollTop).toBeGreaterThan(0);
    act(() => { scroller().scrollTop = 4000; scroller().dispatchEvent(new Event("scroll")); });
    await render();
    expect(rows().length).toBeLessThan(80);
    expect(source.isConnected).toBe(true);
    drag(source, "dragend");
    expect(actions.dragEntry).toHaveBeenLastCalledWith(null);
    expect(source.isConnected).toBe(false);
  });

  it("draws only the rows in view of a full queue, and brings the row the keys reach into view", async () => {
    entries = Array.from({ length: 1000 }, (_, at) => entry(`e${at}`, String(at + 10)));
    const scrolled = vi.fn();
    await render();
    scroller().scrollTo = scrolled;
    expect(rows().length).toBeLessThan(80);
    expect(requests()).toHaveLength(1);
    press("ArrowUp");
    expect(scrolled).toHaveBeenCalled();
  });
});
