/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { __setBackend } from "@/ipc/client";
import { createMockBackend } from "@/ipc/backend-mock";
import type { SortColumn, SortKey } from "@/ipc/types";
import { PreferencesProvider } from "@/store/usePreferences";
import { DEFAULT_PREFERENCES } from "@/lib/preferences";
import { defaultLayout, resolve } from "@/lib/columns";
import { TrackTable } from "./TrackTable";
let host: HTMLDivElement;
let root: Root;
let asked: (readonly string[] | undefined)[];
const noop = () => {};
const onSortChange = vi.fn<(column: SortColumn, summary?: boolean) => void>();
const columns = resolve(defaultLayout());
const render = (sort: SortKey, descending: boolean) => act(() => root.render(
  <PreferencesProvider value={{ preferences: DEFAULT_PREFERENCES, update: noop, reset: noop }}>
    <TrackTable spec={{ source: { kind: "collection" }, sort, descending, query: "" }}
      onSortChange={onSortChange} title="Collection" query="" onQueryChange={noop} columns={columns}
      onColumnMove={noop} onColumnResize={noop} onColumnToggle={noop} onColumnAutoSize={noop}
      onColumnAutoSizeAll={noop} libraryGeneration={0} />
  </PreferencesProvider>));
const settle = () => act(async () => { await new Promise(resolve => setTimeout(resolve, 30)); });
const heading = (label: string) =>
  [...host.querySelectorAll<HTMLElement>('[role="columnheader"]')].find(cell => cell.textContent === label);
const arrow = (label: string) => heading(label)?.querySelector("svg")?.outerHTML;
beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  Object.defineProperty(HTMLElement.prototype, "offsetHeight", { configurable: true, get: () => 600 });
  Object.defineProperty(HTMLElement.prototype, "offsetWidth", { configurable: true, get: () => 1200 });
  HTMLCanvasElement.prototype.getContext = (() => null) as typeof HTMLCanvasElement.prototype.getContext;
  asked = [];
  onSortChange.mockReset();
  const mock = createMockBackend({ trackCount: 20, latencyMs: 0 });
  __setBackend({ ...mock, fetchRows: (...args) => { asked.push(args[3]); return mock.fetchRows(...args); } });
  host = document.createElement("div"); document.body.append(host); root = createRoot(host);
});
afterEach(() => { act(() => root.unmount()); host.remove(); __setBackend(null); });

it("sorts by the Preview heading, which explains build-up and drop on hover", async () => {
  render("trackNo", false); await settle(); await settle();
  expect(heading("Preview")?.title).toMatch(/sort by build-up, the part before the drop/);
  expect(heading("Preview")?.hasAttribute("data-sorted")).toBe(false);
  expect(arrow("Preview")).toBeUndefined();
  act(() => heading("Preview")?.click());
  expect(onSortChange.mock.calls).toEqual([["preview"]]);
});

it("points the Preview heading's arrow the way another column's points for the same direction", async () => {
  render("preview", true); await settle();
  expect(heading("Preview")?.getAttribute("data-sorted")).toBe("true");
  const down = arrow("Preview");
  expect(down).toBeDefined();
  render("bpm", true); await settle();
  expect(arrow("BPM")).toBe(down);
  expect(arrow("Preview")).toBeUndefined();
  render("preview", false); await settle();
  const up = arrow("Preview");
  expect(up).toBeDefined();
  expect(up).not.toBe(down);
  render("bpm", false); await settle();
  expect(arrow("BPM")).toBe(up);
});

it("asks for the drop with the Preview column and marks it on the rows that have one", async () => {
  render("trackNo", false); await settle(); await settle();
  expect(asked.length).toBeGreaterThan(0);
  expect(asked.every(extra => extra?.includes("preview"))).toBe(true);
  const cells = [...host.querySelectorAll<HTMLElement>('[role="gridcell"][data-col="preview"]')];
  const lines = cells.map(cell => cell.querySelector<HTMLElement>("[data-preview-drop]")?.style.left ?? null);
  // The mock's first rows drop at 0, 1/16, 2/16 and 3/16 of a 122px waveform;
  // the fifth is analysed and has no drop.
  expect(lines.slice(0, 5)).toEqual(["0px", "8px", "15px", "23px", null]);
  expect(cells[4]?.querySelector("canvas")).not.toBeNull();
  // Nothing in the cell reads as text: the drop is drawn, not printed.
  expect(cells[1]?.textContent).toBe("");
});
