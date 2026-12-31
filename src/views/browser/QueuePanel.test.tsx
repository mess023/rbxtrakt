/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { createMockBackend } from "@/ipc/backend-mock";
import { __setBackend } from "@/ipc/client";
import type { RowDto } from "@/ipc/types";
import type { QueueEntry } from "@/lib/playQueue";
import type { QueueActions } from "@/lib/queueShell";
import { QueuePanel, type QueuePanelProps } from "./QueuePanel";

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  localStorage.clear();
  __setBackend(createMockBackend({ trackCount: 20, latencyMs: 0 }));
  // The list is virtualised, and jsdom gives it no height to draw rows in.
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(600);
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(400);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(() => { act(() => root.unmount()); host.remove(); __setBackend(null); vi.restoreAllMocks(); });

const entry = (id: string, played = false): QueueEntry =>
  ({ id, row: { id: `t${id}`, title: `Title ${id}`, artist: `Artist ${id}` } as RowDto, played });

const spies = () => ({
  change: vi.fn(), sort: vi.fn(), dropTracks: vi.fn(), play: vi.fn(), dragEntry: vi.fn(),
  toggleKeepFlow: vi.fn(), save: vi.fn(), deleteFiles: vi.fn(), rate: vi.fn(), refuse: vi.fn(),
}) satisfies QueueActions;

function render(extra: Partial<QueuePanelProps> = {}) {
  const actions = spies();
  const props: QueuePanelProps = {
    entries: [entry("a"), entry("b", true), entry("c")],
    dragging: false, keepFlow: false, readOnly: false, libraryGeneration: 0, pending: new Map(), loaded: [], sort: null,
    detached: false, onDetach: vi.fn(), actions, ...extra,
  };
  act(() => { root.render(<QueuePanel {...props} />); });
  return { props, actions };
}

const rows = () => [...host.querySelectorAll<HTMLElement>('[role="row"][aria-selected]')];
const button = (label: string) => [...host.querySelectorAll("button")].find((b) => b.textContent === label)!;

function dragEvent(type: string, target: Element, clientY = 0) {
  const event = new Event(type, { bubbles: true, cancelable: true }) as Event & { clientY: number; dataTransfer: object };
  event.clientY = clientY;
  event.dataTransfer = { setData: vi.fn(), setDragImage: vi.fn(), effectAllowed: "", dropEffect: "" };
  act(() => { target.dispatchEvent(event); });
}

describe("QueuePanel", () => {
  // jsdom lays nothing out: the rows start at 0 and are 25 pixels high each.
  const list = () => host.querySelector('[data-testid="queue-drop"]')!;

  it("takes tracks dragged from a list, at the end or at the half of the row they are dropped on", () => {
    const { actions } = render({ dragging: true });
    dragEvent("dragover", list(), 500);
    expect(rows()[2]!.dataset.drop).toBe("below");
    dragEvent("drop", list(), 500);
    expect(actions.dropTracks).toHaveBeenLastCalledWith(3);
    dragEvent("drop", rows()[1]!, 30);
    expect(actions.dropTracks).toHaveBeenLastCalledWith(1);
    dragEvent("drop", rows()[1]!, 45);
    expect(actions.dropTracks).toHaveBeenLastCalledWith(2);
  });

  it("refuses a drop while nothing is being dragged", () => {
    const { actions } = render();
    dragEvent("drop", list());
    expect(actions.dropTracks).not.toHaveBeenCalled();
    expect(actions.change).not.toHaveBeenCalled();
  });

  it("moves the whole selection when one of its rows is dragged, and tells the shell which row is held", () => {
    const { actions } = render();
    act(() => { rows()[0]!.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0 })); });
    act(() => { rows()[1]!.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0, ctrlKey: true })); });
    dragEvent("dragstart", rows()[1]!);
    expect(actions.dragEntry).toHaveBeenLastCalledWith("b");
    dragEvent("drop", list(), 500);
    expect(actions.change).toHaveBeenCalledExactlyOnceWith({ kind: "move", ids: ["a", "b"], at: 3 });
    expect(actions.dropTracks).not.toHaveBeenCalled();
    dragEvent("dragend", rows()[1]!);
    expect(actions.dragEntry).toHaveBeenLastCalledWith(null);
  });

  it("removes the selected rows with Delete", () => {
    const { actions } = render();
    act(() => { rows()[0]!.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0 })); });
    act(() => { host.querySelector('[role="grid"]')!.dispatchEvent(new KeyboardEvent("keydown", { key: "Delete", bubbles: true })); });
    expect(actions.change).toHaveBeenCalledWith({ kind: "remove", ids: ["a"] });
  });

  it("plays a row on PLAYER 1 when it is double-clicked, played or not", () => {
    const { actions } = render();
    act(() => { rows()[1]!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
    expect(actions.play).toHaveBeenCalledWith("b");
  });

  it("marks played rows so they are drawn grey", () => {
    render();
    expect(rows().map((row) => row.hasAttribute("data-played"))).toEqual([false, true, false]);
  });

  it("offers to clear the played marks from the right-click menu", () => {
    const { actions } = render();
    act(() => { rows()[0]!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })); });
    const clear = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.textContent === "Clear played marks")!;
    act(() => clear.click());
    expect(actions.change).toHaveBeenCalledWith({ kind: "clearPlayed" });
  });

  it("hands the selected collection tracks over for deletion, each once, and leaves the queue to the shell", async () => {
    const track = (id: string, trackId: string): QueueEntry => ({ ...entry(id), row: { ...entry(id).row, id: trackId } });
    const entries = [track("a", "7"), track("b", "7"), track("c", "file:C:/loose.mp3")];
    const item = () => [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')]
      .find((b) => b.textContent === "Remove from Collection and Delete File")!;
    const open = (at: number, ctrlKey = false) => {
      act(() => { rows()[at]!.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0, ctrlKey })); });
      act(() => { rows()[at]!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })); });
    };
    const { actions } = render({ entries });
    // The current rows of the two copies land.
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 10)); });
    // Not in the collection: nothing to remove it from.
    open(2);
    expect(item().disabled || item().getAttribute("aria-disabled") === "true").toBe(true);
    act(() => { document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
    open(0, true);
    open(1, true);
    act(() => item().click());
    expect(actions.deleteFiles).toHaveBeenCalledWith(["7"]);
    expect(actions.change).not.toHaveBeenCalled();
  });

  it("shuffles the unplayed rows, and only with two or more of them", () => {
    const { actions } = render();
    act(() => button("Shuffle").click());
    expect(actions.change).toHaveBeenCalledWith({ kind: "shuffle" });
    render({ entries: [entry("a"), entry("b", true)] });
    expect(button("Shuffle").disabled).toBe(true);
  });

  it("asks for a name before saving the queue as a playlist", () => {
    const { actions } = render();
    act(() => { button("Save as playlist").click(); });
    const input = document.querySelector<HTMLInputElement>('[role="dialog"] input')!;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "  Friday  ");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    act(() => { document.querySelector<HTMLButtonElement>('[role="dialog"] button[type="submit"]')!.click(); });
    expect(actions.save).toHaveBeenCalledWith("Friday");
    expect(document.querySelector('[role="dialog"]')).toBeNull();
  });

  it("walks its own rows with the arrow keys and keeps them from the track list", () => {
    render();
    const heard = vi.fn();
    window.addEventListener("keydown", heard);
    const press = (key: string) => {
      act(() => { host.querySelector('[role="grid"]')!.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })); });
    };
    press("ArrowDown");
    press("ArrowDown");
    press("ArrowUp");
    window.removeEventListener("keydown", heard);
    expect(rows().map((row) => row.getAttribute("aria-selected"))).toEqual(["true", "false", "false"]);
    expect(heard).not.toHaveBeenCalled();
  });

  it("switches Keep this flow going, also with nothing in the queue", () => {
    const { actions } = render({ entries: [] });
    expect(button("Keep this flow going").getAttribute("aria-pressed")).toBe("false");
    act(() => { button("Keep this flow going").click(); });
    expect(actions.toggleKeepFlow.mock.calls).toEqual([[]]);
    render({ keepFlow: true });
    expect(button("Keep this flow going").getAttribute("aria-pressed")).toBe("true");
  });

  it("cannot save an empty queue or into a read-only library", () => {
    render({ entries: [] });
    expect(button("Save as playlist").disabled).toBe(true);
    render({ readOnly: true });
    expect(button("Save as playlist").disabled).toBe(true);
  });

  it("goes to its own window and back with one button, and pins only there", () => {
    const labelled = (label: string) => host.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`);
    const { props } = render();
    act(() => labelled("Open the queue in its own window")!.click());
    expect(props.onDetach).toHaveBeenCalledTimes(1);
    expect(labelled("Keep the window on top")).toBeNull();
    const onPin = vi.fn();
    render({ detached: true, pinned: true, onPin });
    expect(labelled("Put the queue back in the main window")).not.toBeNull();
    expect(labelled("Keep the window on top")!.getAttribute("aria-pressed")).toBe("true");
    act(() => labelled("Keep the window on top")!.click());
    expect(onPin).toHaveBeenCalledTimes(1);
  });
});
