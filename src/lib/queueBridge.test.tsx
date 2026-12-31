/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { __setBackend } from "@/ipc/client";
import type { Backend, RowDto } from "@/ipc/types";
import type { QueueEntry } from "./playQueue";
import { askInMainWindow, connectQueue, saveQueuePinned, useQueueWindowLink } from "./queueBridge";
import type { QueueActions, QueueState } from "./queueShell";

const entry = (id: string): QueueEntry => ({ id, row: { id: `t${id}`, title: id, artist: "" } as RowDto, played: false });
const base: QueueState = {
  entries: [entry("a"), entry("b")], dragging: false, keepFlow: false, readOnly: false, libraryGeneration: 1, pending: new Map(), loaded: [], sort: null,
};
const actions = {
  change: vi.fn(), sort: vi.fn(), dropTracks: vi.fn(), play: vi.fn(), dragEntry: vi.fn(),
  toggleKeepFlow: vi.fn(), save: vi.fn(), deleteFiles: vi.fn(), rate: vi.fn(), refuse: vi.fn(),
} satisfies QueueActions;

function Main({ on = true, state }: { on?: boolean; state: QueueState }) {
  useQueueWindowLink(on, state, actions);
  return null;
}

let root: Root;
let open: { close: () => void }[];
const settle = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 20)); });
const main = async (state: QueueState, on = true) => { act(() => root.render(<Main on={on} state={state} />)); await settle(); };
function connect(onGone = vi.fn()) {
  const states: QueueState[] = [];
  const link = connectQueue((state) => states.push(state), onGone);
  open.push(link);
  return { ...link, states };
}
/** Everything posted by the main window, as it goes over the channel. */
function overhear() {
  const channel = new BroadcastChannel("rbl.queue");
  open.push(channel);
  const posted: { state: Partial<QueueState> }[] = [];
  channel.onmessage = ({ data }: MessageEvent<{ to: string; state: Partial<QueueState> }>) => { if (data.to === "window") posted.push(data); };
  return { channel, posted };
}

beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  open = [];
  root = createRoot(document.createElement("div"));
});
afterEach(() => {
  act(() => root.unmount());
  for (const link of open) link.close();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
  localStorage.clear();
  __setBackend(null);
});

it("gives a window that opens the whole state, and each change after it", async () => {
  await main(base);
  const queue = connect();
  await settle();
  expect(queue.states).toEqual([base]);
  await main({ ...base, dragging: true });
  expect(queue.states.at(-1)).toEqual({ ...base, dragging: true });
  await main({ ...base, entries: [entry("c")] });
  expect(queue.states.at(-1)?.entries.map((e) => e.id)).toEqual(["c"]);
});

it("reaches a window that asked before the main one was listening", async () => {
  const queue = connect();
  await settle();
  expect(queue.states).toEqual([]);
  await main(base);
  expect(queue.states).toEqual([base]);
});

it("posts nothing for a render without a change, and the rows only when they changed", async () => {
  const { posted } = overhear();
  await main(base);
  await main(base);
  expect(posted).toHaveLength(1);
  await main({ ...base, keepFlow: true });
  expect(posted).toHaveLength(2);
  expect(posted[1]!.state).not.toHaveProperty("entries");
});

it("runs what the window asks for, and nothing it does not know", async () => {
  await main(base);
  const queue = connect();
  const { channel } = overhear();
  queue.actions.change({ kind: "move", ids: ["a"], at: 2 });
  queue.actions.sort("bpm", true);
  queue.actions.dragEntry(null);
  queue.actions.rate("ta", 4);
  await settle();
  expect(actions.change).toHaveBeenCalledWith({ kind: "move", ids: ["a"], at: 2 });
  expect(actions.sort).toHaveBeenCalledWith("bpm", true);
  expect(actions.dragEntry).toHaveBeenCalledWith(null);
  expect(actions.rate).toHaveBeenCalledWith("ta", 4);
  vi.clearAllMocks();
  for (const message of [
    null, "play", { name: "play", args: ["a"] }, { to: "main" },
    { to: "main", name: "toString", args: [] }, { to: "main", name: "quit", args: [] },
    { to: "main", name: "play", args: [7] }, { to: "main", name: "play" },
    { to: "main", name: "change", args: [{ kind: "move", ids: ["a"] }] }, { to: "main", name: "deleteFiles", args: [[1]] },
  ]) channel.postMessage(message);
  await settle();
  for (const action of Object.values(actions)) expect(action).not.toHaveBeenCalled();
});

it("stops listening once the Queue is docked again", async () => {
  await main(base);
  const queue = connect();
  await settle();
  await main(base, false);
  queue.actions.play("a");
  await main({ ...base, keepFlow: true }, false);
  expect(actions.play).not.toHaveBeenCalled();
  expect(queue.states).toHaveLength(1);
});

it("hears that the main window has gone for good, but not of one that came back", async () => {
  // The lock is free, so there is no main window.
  const request = vi.fn((_name: string, options: { signal: AbortSignal }, held: () => unknown) =>
    options.signal.aborted ? Promise.reject(new Error("aborted")) : Promise.resolve(held()));
  vi.stubGlobal("navigator", { locks: { request } });
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const onGone = vi.fn();
    const queue = connect(onGone);
    const { channel } = overhear();
    await vi.advanceTimersByTimeAsync(3000);
    channel.postMessage({ to: "window", state: base });
    await vi.waitFor(() => { expect(queue.states).toHaveLength(1); });
    await vi.advanceTimersByTimeAsync(2500);
    expect(onGone).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(5000);
    expect(onGone).toHaveBeenCalledTimes(1);
  } finally {
    vi.useRealTimers();
  }
});

it("asks in the main window, which a pinned Queue window does not cover meanwhile", async () => {
  const calls: string[] = [];
  const note = (name: string) => (on?: boolean) => { calls.push(on === undefined ? name : `${name} ${on}`); return Promise.resolve(); };
  __setBackend({ pinQueueWindow: note("pin"), focusMainWindow: note("focus") } as unknown as Backend);
  await askInMainWindow(note("ask"));
  expect(calls).toEqual(["focus", "ask"]);
  calls.length = 0;
  saveQueuePinned(true);
  await askInMainWindow(note("ask"));
  expect(calls).toEqual(["pin false", "focus", "ask", "pin true"]);
});
