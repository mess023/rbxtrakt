/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { RowDto } from "@/ipc/types";
import type { QueueEntry } from "@/lib/playQueue";
import { QueuePanel, type QueuePanelProps } from "./QueuePanel";

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(() => { act(() => root.unmount()); host.remove(); });

const entry = (id: string, played = false): QueueEntry =>
  ({ id, row: { id: `t${id}`, title: `Title ${id}`, artist: `Artist ${id}` } as RowDto, played });

function render(extra: Partial<QueuePanelProps> = {}) {
  const props: QueuePanelProps = {
    entries: [entry("a"), entry("b", true), entry("c")],
    onChange: vi.fn(),
    dragging: false,
    onDropTracks: vi.fn(),
    onPlay: vi.fn(),
    onDragEntry: vi.fn(),
    keepFlow: false,
    onKeepFlow: vi.fn(),
    onSave: vi.fn(),
    onDeleteFiles: vi.fn(),
    readOnly: false,
    ...extra,
  };
  act(() => { root.render(<QueuePanel {...props} />); });
  return props;
}

const rows = () => [...host.querySelectorAll<HTMLElement>('[role="option"]')];
const button = (label: string) => [...host.querySelectorAll("button")].find((b) => b.textContent === label)!;

function dragEvent(type: string, target: Element) {
  const event = new Event(type, { bubbles: true, cancelable: true }) as Event & { clientY: number; dataTransfer: object };
  event.clientY = 0;
  event.dataTransfer = { setData: vi.fn(), effectAllowed: "", dropEffect: "" };
  act(() => { target.dispatchEvent(event); });
}

describe("QueuePanel", () => {
  it("takes tracks dragged from a list, at the end or before the row they are dropped on", () => {
    const props = render({ dragging: true });
    dragEvent("dragover", host.querySelector('[data-testid="queue-drop"]')!);
    dragEvent("drop", host.querySelector('[data-testid="queue-drop"]')!);
    expect(props.onDropTracks).toHaveBeenLastCalledWith(3);
    // jsdom lays nothing out, so the pointer is on a row's upper half.
    dragEvent("drop", rows()[1]!);
    expect(props.onDropTracks).toHaveBeenLastCalledWith(1);
  });

  it("refuses a drop while nothing is being dragged", () => {
    const props = render();
    dragEvent("drop", host.querySelector('[data-testid="queue-drop"]')!);
    expect(props.onDropTracks).not.toHaveBeenCalled();
  });

  it("removes the selected rows with Delete", () => {
    const props = render();
    act(() => { rows()[0]!.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0 })); });
    act(() => { host.querySelector('[role="listbox"]')!.dispatchEvent(new KeyboardEvent("keydown", { key: "Delete", bubbles: true })); });
    const update = vi.mocked(props.onChange).mock.calls[0]![0];
    expect(update([...props.entries]).map((e) => e.id)).toEqual(["b", "c"]);
  });

  it("plays a row on PLAYER 1 when it is double-clicked, played or not", () => {
    const props = render();
    act(() => { rows()[1]!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
    expect(props.onPlay).toHaveBeenCalledWith(props.entries[1]);
  });

  it("marks played rows so they are drawn grey", () => {
    render();
    expect(rows().map((row) => row.hasAttribute("data-played"))).toEqual([false, true, false]);
  });

  it("offers to clear the played marks from the right-click menu", () => {
    const props = render();
    act(() => { rows()[0]!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })); });
    const clear = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.textContent === "Clear played marks")!;
    act(() => clear.click());
    const update = vi.mocked(props.onChange).mock.calls[0]![0];
    expect(update([...props.entries]).some((e) => e.played)).toBe(false);
  });

  it("hands the selected collection tracks over for deletion, each once, and leaves the queue to the shell", () => {
    const track = (id: string, trackId: string): QueueEntry => ({ ...entry(id), row: { ...entry(id).row, id: trackId } });
    const list = [track("a", "7"), track("b", "7"), track("c", "file:C:/loose.mp3")];
    const item = () => [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')]
      .find((b) => b.textContent === "Remove from Collection and Delete File")!;
    const open = (at: number, ctrlKey = false) => {
      act(() => { rows()[at]!.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0, ctrlKey })); });
      act(() => { rows()[at]!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })); });
    };
    const props = render({ entries: list });
    // Not in the collection: nothing to remove it from.
    open(2);
    expect(item().disabled || item().getAttribute("aria-disabled") === "true").toBe(true);
    act(() => { document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
    open(0, true);
    open(1, true);
    act(() => item().click());
    expect(props.onDeleteFiles).toHaveBeenCalledWith(["7"]);
    expect(props.onChange).not.toHaveBeenCalled();
  });

  it("shuffles the unplayed rows, and only with two or more of them", () => {
    const props = render();
    act(() => button("Shuffle").click());
    const update = vi.mocked(props.onChange).mock.calls[0]![0];
    const after = update([...props.entries]);
    expect(after[1]?.id).toBe("b");
    expect(after.map((e) => e.id).sort()).toEqual(["a", "b", "c"]);
    render({ entries: [entry("a"), entry("b", true)] });
    expect(button("Shuffle").disabled).toBe(true);
  });

  it("asks for a name before saving the queue as a playlist", () => {
    const props = render();
    act(() => { button("Save as playlist").click(); });
    const input = document.querySelector<HTMLInputElement>('[role="dialog"] input')!;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "  Friday  ");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    act(() => { document.querySelector<HTMLButtonElement>('[role="dialog"] button[type="submit"]')!.click(); });
    expect(props.onSave).toHaveBeenCalledWith("Friday");
    expect(document.querySelector('[role="dialog"]')).toBeNull();
  });

  it("walks its own rows with the arrow keys and keeps them from the track list", () => {
    render();
    const heard = vi.fn();
    window.addEventListener("keydown", heard);
    const press = (key: string) => {
      act(() => { host.querySelector('[role="listbox"]')!.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })); });
    };
    press("ArrowDown");
    press("ArrowDown");
    press("ArrowUp");
    window.removeEventListener("keydown", heard);
    expect(rows().map((row) => row.getAttribute("aria-selected"))).toEqual(["true", "false", "false"]);
    expect(heard).not.toHaveBeenCalled();
  });

  it("switches Keep this flow going, also with nothing in the queue", () => {
    const props = render({ entries: [] });
    expect(button("Keep this flow going").getAttribute("aria-pressed")).toBe("false");
    act(() => { button("Keep this flow going").click(); });
    expect(props.onKeepFlow).toHaveBeenCalledTimes(1);
    render({ keepFlow: true });
    expect(button("Keep this flow going").getAttribute("aria-pressed")).toBe("true");
  });

  it("cannot save an empty queue or into a read-only library", () => {
    render({ entries: [] });
    expect(button("Save as playlist").disabled).toBe(true);
    render({ readOnly: true });
    expect(button("Save as playlist").disabled).toBe(true);
  });
});
