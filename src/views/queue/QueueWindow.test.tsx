/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { __setBackend } from "@/ipc/client";
import type { Backend } from "@/ipc/types";
import type { QueueState } from "@/lib/queueShell";
import { startPreview } from "@/store/usePreview";
import type { QueuePanelProps } from "@/views/browser/QueuePanel";
import { QueueWindow } from "./QueueWindow";

const held = vi.hoisted((): { panel: QueuePanelProps | null } => ({ panel: null }));
vi.mock("@/views/browser/QueuePanel", () => ({
  QueuePanel: (props: QueuePanelProps) => { held.panel = props; return null; },
}));

const state: QueueState = {
  entries: [], dragging: false, keepFlow: true, readOnly: false, libraryGeneration: 3, pending: new Map(), loaded: ["7"], sort: null,
};
const pinQueueWindow = vi.fn((_on: boolean) => Promise.resolve());
const closeQueueWindow = vi.fn(() => Promise.resolve());

let root: Root;
let shell: BroadcastChannel;
let received: { name?: string; args?: unknown[]; hello?: boolean }[];
const settle = (ms = 20) => act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); });
const send = async (next: Partial<QueueState>) => { shell.postMessage({ to: "window", state: next }); await settle(); };
const mount = async () => { act(() => root.render(<QueueWindow />)); await settle(); };

beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  __setBackend({ pinQueueWindow, closeQueueWindow } as unknown as Backend);
  held.panel = null;
  received = [];
  shell = new BroadcastChannel("rbl.queue");
  shell.onmessage = ({ data }: MessageEvent<{ to: string; name?: string }>) => { if (data.to === "main") received.push(data); };
  root = createRoot(document.createElement("div"));
});
afterEach(() => {
  act(() => root.unmount());
  shell.close();
  localStorage.clear();
  __setBackend(null);
  vi.clearAllMocks();
});

it("asks for the state, draws the panel once it is there, and puts it back in the main window", async () => {
  await mount();
  expect(received).toEqual([{ to: "main", hello: true }]);
  expect(held.panel).toBeNull();
  await send(state);
  expect(held.panel).toMatchObject({ ...state, detached: true, pinned: false });
  held.panel!.actions.play("q-1");
  await settle();
  expect(received.at(-1)).toMatchObject({ name: "play", args: ["q-1"] });
  held.panel!.onDetach();
  await settle();
  expect(closeQueueWindow).toHaveBeenCalledTimes(1);
});

it("has the main window say why a preview could not start", async () => {
  __setBackend({ pinQueueWindow, previewPlay: () => Promise.reject(new Error("The file is missing.")) } as unknown as Backend);
  await mount();
  await act(() => startPreview("1", 0, 1000));
  await settle();
  expect(received.at(-1)).toMatchObject({ name: "refuse", args: ["The file is missing."] });
});

it("remembers the pin for the next time the window opens", async () => {
  await mount();
  await send(state);
  expect(pinQueueWindow).toHaveBeenLastCalledWith(false);
  act(() => held.panel!.onPin?.());
  await settle();
  expect(held.panel!.pinned).toBe(true);
  expect(pinQueueWindow).toHaveBeenLastCalledWith(true);
  act(() => root.unmount());
  pinQueueWindow.mockClear();
  root = createRoot(document.createElement("div"));
  await mount();
  await send(state);
  expect(held.panel!.pinned).toBe(true);
  expect(pinQueueWindow.mock.calls).toEqual([[true]]);
});

it("takes a drop for a moment after the drag has ended in the main window", async () => {
  await mount();
  await send({ ...state, dragging: true });
  expect(held.panel!.dragging).toBe(true);
  await send({ dragging: false });
  expect(held.panel!.dragging).toBe(true);
  await settle(600);
  expect(held.panel!.dragging).toBe(false);
});

it("lets go of a dragged row a moment late, unless another one is dragged by then", async () => {
  await mount();
  await send(state);
  const dragged = () => received.flatMap((message) => (message.name === "dragEntry" ? [message.args?.[0]] : []));
  held.panel!.actions.dragEntry("q-1");
  held.panel!.actions.dragEntry(null);
  held.panel!.actions.dragEntry("q-2");
  await settle(600);
  expect(dragged()).toEqual(["q-1", "q-2"]);
  held.panel!.actions.dragEntry(null);
  await settle();
  expect(dragged()).toEqual(["q-1", "q-2"]);
  await settle(600);
  expect(dragged()).toEqual(["q-1", "q-2", null]);
});

it("refuses a file from the desktop, which would replace the page", async () => {
  await mount();
  const over = (types: string[]) => {
    const event = Object.assign(new Event("dragover", { bubbles: true, cancelable: true }), { dataTransfer: { types, dropEffect: "copy" } });
    document.body.dispatchEvent(event);
    return [event.defaultPrevented, event.dataTransfer.dropEffect];
  };
  expect(over(["Files"])).toEqual([true, "none"]);
  expect(over(["text/plain"])).toEqual([false, "copy"]);
});
