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
  toggleKeepFlow: vi.fn(), save: vi.fn(), deleteFiles: vi.fn(), rate: vi.fn(),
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

  it("draws only the rows in view of a full queue, and brings the row the keys reach into view", async () => {
    entries = Array.from({ length: 1000 }, (_, at) => entry(`e${at}`, String(at + 10)));
    const scrolled = vi.fn();
    HTMLElement.prototype.scrollTo = scrolled as typeof HTMLElement.prototype.scrollTo;
    await render();
    expect(rows().length).toBeLessThan(80);
    expect(requests()).toHaveLength(1);
    act(() => {
      host.querySelector('[role="grid"]')!.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true, cancelable: true }));
    });
    expect(scrolled).toHaveBeenCalled();
  });
});
