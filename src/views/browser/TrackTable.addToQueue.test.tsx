/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { createMockBackend } from "@/ipc/backend-mock";
import { __setBackend } from "@/ipc/client";
import type { ViewSpec } from "@/ipc/types";
import { defaultLayout, resolve } from "@/lib/columns";
import { detectPlatform } from "@/lib/shortcuts";
import { TrackTable, type TrackDrag } from "./TrackTable";

const columns = resolve(defaultLayout());
const noop = () => {};
const settle = () => act(async () => { await new Promise((done) => setTimeout(done, 15)); });

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  Object.defineProperty(HTMLElement.prototype, "offsetHeight", { configurable: true, get: () => 600 });
  Object.defineProperty(HTMLElement.prototype, "offsetWidth", { configurable: true, get: () => 1200 });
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
});

it("hands Add To Queue the selected tracks in list order, in a read-only library too", async () => {
  const backend = createMockBackend({ trackCount: 4, writable: true, latencyMs: 0 });
  __setBackend(backend);
  const spec: ViewSpec = { source: { kind: "collection" }, sort: "title", descending: true, query: "" };
  const view = await backend.openView(spec);
  const listed = await backend.viewIdsInRange(view.viewId, 0, view.len - 1);
  const onAddToQueue = vi.fn<(tracks: TrackDrag) => void>();
  act(() => root.render(
    <TrackTable spec={spec} onSortChange={noop} title="Collection" query="" onQueryChange={noop} columns={columns}
      onColumnMove={noop} onColumnResize={noop} onColumnToggle={noop} onColumnAutoSize={noop} onColumnAutoSizeAll={noop}
      onAddToQueue={onAddToQueue} readOnly />,
  ));
  await settle();
  await settle();
  act(() => {
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "a", bubbles: true, ...(detectPlatform().mac ? { metaKey: true } : { ctrlKey: true }) }));
  });
  await settle();
  const rows = host.querySelectorAll('[role="row"][aria-selected="true"]');
  act(() => { rows[2]?.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })); });
  const item = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((el) => el.textContent === "Add To Queue");
  act(() => item?.click());
  expect(listed).toHaveLength(4);
  expect(onAddToQueue).toHaveBeenCalledOnce();
  expect(onAddToQueue.mock.calls[0]?.[0].ids).toEqual(listed);
});
