/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { createMockBackend } from "@/ipc/backend-mock";
import { __setBackend } from "@/ipc/client";
import type { AllDuplicateTrack, AllDuplicates as DuplicateList, Backend, DuplicateRemoval, RemovedDuplicates } from "@/ipc/types";
import { AllDuplicates } from "./AllDuplicates";

declare global { var IS_REACT_ACT_ENVIRONMENT: boolean; }

const MB = 1024 ** 2;
const GB = 1024 ** 3;

const stub = {
  allDuplicates: vi.fn(),
  duplicateExactCopies: vi.fn(),
  edits: { duplicatesDeletePreview: vi.fn(), removeDuplicatesAndDeleteFiles: vi.fn() },
  confirm: vi.fn(),
  tell: vi.fn(),
};

/** A synthetic track: an invented path, a 320 kbps MP3 unless told otherwise. */
const track = (id: string, over: Partial<AllDuplicateTrack> = {}): AllDuplicateTrack => ({
  id,
  path: `/synthetic/${id}.mp3`,
  format: "MP3",
  lossless: false,
  bitDepth: 0,
  sampleRate: 44100,
  bitrate: 320,
  durationSec: 304,
  sizeBytes: 12 * MB,
  present: true,
  complete: true,
  ...over,
});

/** Two invented groups, each best first: the first ends in two files of one size. */
const list = (): DuplicateList => ({
  generation: 7,
  groups: [
    {
      title: "Synthetic Dawn",
      artist: "Test Artist A",
      tracks: [
        track("11", { path: "/synthetic/a/dawn.aiff", format: "AIFF", lossless: true, bitDepth: 24, sampleRate: 96000, bitrate: 4608, durationSec: 305, sizeBytes: 200 * MB }),
        track("12", { path: "/synthetic/a/dawn.mp3" }),
        track("13", { path: "/synthetic/b/dawn copy.mp3" }),
      ],
    },
    {
      title: "Synthetic Dusk",
      artist: "",
      tracks: [
        track("21", { path: "/synthetic/a/dusk.flac", format: "FLAC", lossless: true, bitDepth: 16, sampleRate: 44100, bitrate: 0, sizeBytes: 30 * MB }),
        track("22", { path: "/synthetic/a/dusk.wav", format: "WAV", lossless: true, bitDepth: 16, sampleRate: 44100, bitrate: 1411, sizeBytes: 20 * MB, complete: false }),
        track("23", { path: "/synthetic/gone/dusk.m4a", format: "M4A", bitrate: 256, sizeBytes: 5 * MB, present: false, complete: false }),
      ],
    },
  ],
});

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  HTMLDialogElement.prototype.showModal = vi.fn();
  HTMLDialogElement.prototype.close = vi.fn();
  // The screen talks to this stub, or to the app's own mock backend further down.
  __setBackend(stub as unknown as Backend);
  stub.allDuplicates.mockReset().mockImplementation(() => Promise.resolve(list()));
  stub.duplicateExactCopies.mockReset().mockResolvedValue([]);
  stub.edits.duplicatesDeletePreview.mockReset().mockResolvedValue({ tracks: 1, files: 1, bytes: 12 * MB, kept: 0 });
  stub.edits.removeDuplicatesAndDeleteFiles.mockReset();
  stub.confirm.mockReset().mockResolvedValue(true);
  stub.tell.mockReset().mockResolvedValue(undefined);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  __setBackend(null);
});

/** Lets every pending backend answer land and the screen draw it. */
const settle = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 10)); });

const rows = () => [...host.querySelectorAll<HTMLElement>("[data-missing]")];
const boxes = () => [...host.querySelectorAll<HTMLInputElement>("input[type=checkbox]")];
const button = (name: string) => [...host.querySelectorAll("button")].find((item) => item.textContent === name) as HTMLButtonElement;
const ticks = () => boxes().map((box) => box.checked);
const SELECT = "select all lowest quality";
const DELETE = "DELETE SELECTED PERMANENTLY";

const spies = { onWrote: vi.fn(), onFailed: vi.fn(), onClose: vi.fn() };

async function render(readOnly = false, generation = 7) {
  act(() => root.render(<AllDuplicates readOnly={readOnly} generation={generation} {...spies} />));
  await settle();
}

beforeEach(() => {
  spies.onWrote.mockReset();
  spies.onFailed.mockReset();
  spies.onClose.mockReset();
});

describe("the list", () => {
  it("shows every group best first with format, quality, duration, size, path and markers", async () => {
    await render();
    expect(host.querySelector("h2")?.textContent).toBe("All Duplicates");
    expect(rows().map((row) => row.querySelector("[title^='/synthetic/']")?.textContent)).toEqual([
      "/synthetic/a/dawn.aiff", "/synthetic/a/dawn.mp3", "/synthetic/b/dawn copy.mp3",
      "/synthetic/a/dusk.flac", "/synthetic/a/dusk.wav", "/synthetic/gone/dusk.m4a",
    ]);
    // Every cell after the tick box.
    const cells = (row: number) => [...rows()[row]!.children].slice(1).map((cell) => cell.textContent);
    expect(cells(0)).toEqual(["AIFF", "24-bit / 96 kHz", "05:05", "200 MB", "/synthetic/a/dawn.aiff", ""]);
    expect(cells(1)).toEqual(["MP3", "320 kbps", "05:04", "12 MB", "/synthetic/a/dawn.mp3", ""]);
    expect(cells(4)).toEqual(["WAV", "16-bit / 44.1 kHz", "05:04", "20 MB", "/synthetic/a/dusk.wav", "Incomplete"]);
    expect(cells(5)).toEqual(["M4A", "256 kbps", "05:04", "5.0 MB", "/synthetic/gone/dusk.m4a", "Missing"]);
    expect([...host.querySelectorAll("section > header")].map((head) => head.textContent))
      .toEqual(["Synthetic Dawn — Test Artist A", "Synthetic Dusk"]);
    expect(host.querySelector("footer")?.textContent).toContain("2 groups, 6 tracks");
    expect(host.querySelector("footer")?.textContent).toContain("0 ticked (0.0 MB)");
    expect(ticks()).toEqual([false, false, false, false, false, false]);
  });

  it("says so when there are no duplicates", async () => {
    stub.allDuplicates.mockResolvedValue({ generation: 7, groups: [] });
    await render();
    expect(host.textContent).toContain("No duplicates.");
    expect(button(SELECT).disabled).toBe(true);
  });

  it("explains its terms of art on hover", async () => {
    await render();
    const titled = (text: string) => [...host.querySelectorAll<HTMLElement>("[title]")].find((item) => item.textContent === text)?.title ?? "";
    expect(titled("Format")).toContain("lossless");
    expect(titled("Quality")).toContain("bit depth");
    expect(titled("Quality")).toContain("sample rate");
    expect(titled("Quality")).toContain("bitrate");
    expect(titled("Incomplete")).toContain("shorter than the longest copy");
    expect(titled("Missing")).toContain("not on the disk");
    expect(button(SELECT).title).toContain("every track except the best one");
    expect(button(DELETE).title).not.toBe("");
  });

  it("reports a list that could not be read", async () => {
    stub.allDuplicates.mockRejectedValue(new Error("The library is not loaded."));
    await render();
    expect(spies.onFailed).toHaveBeenCalledWith("The library is not loaded.");
  });
});

describe("ticks and re-reads", () => {
  it("keeps the same rows when it is drawn again, without two siblings sharing a key", async () => {
    const errors = vi.spyOn(console, "error");
    await render();
    act(() => boxes()[1]!.click());
    expect(ticks()).toEqual([false, true, false, false, false, false]);
    expect(host.querySelector("footer")?.textContent).toContain("1 ticked (12 MB)");
    expect(rows()).toHaveLength(6);
    expect(host.querySelectorAll("section")).toHaveLength(2);

    // The library changed: the list is read again and drawn from new objects.
    await render(false, 8);
    expect(stub.allDuplicates).toHaveBeenCalledTimes(2);
    expect(rows()).toHaveLength(6);
    expect(host.querySelectorAll("section")).toHaveLength(2);
    expect(boxes()).toHaveLength(6);
    expect(ticks()).toEqual([false, true, false, false, false, false]);

    act(() => boxes()[2]!.click());
    act(() => boxes()[2]!.click());
    await render(false, 9);
    expect(rows()).toHaveLength(6);
    expect(host.querySelectorAll("section")).toHaveLength(2);
    expect(errors.mock.calls.flat().join(" ")).not.toContain("same key");
    errors.mockRestore();
  });

  it("drops the tick of a track that is no longer listed", async () => {
    await render();
    act(() => boxes()[1]!.click());
    act(() => boxes()[4]!.click());
    const shorter = list();
    shorter.groups[0]!.tracks.splice(1, 1);
    stub.allDuplicates.mockResolvedValue(shorter);
    await render(false, 8);
    expect(rows()).toHaveLength(5);
    expect(ticks()).toEqual([false, false, false, true, false]);
    expect(host.querySelector("footer")?.textContent).toContain("2 groups, 5 tracks");
    expect(host.querySelector("footer")?.textContent).toContain("1 ticked (20 MB)");
  });

  it("drops a group's ticks when a re-read ranks another copy as its best", async () => {
    await render();
    act(() => button(SELECT).click());
    await settle();
    expect(ticks()).toEqual([false, true, true, false, true, true]);
    // The library changed: the first group's second copy is its best now.
    const ranked = list();
    ranked.groups[0]!.tracks.reverse();
    stub.allDuplicates.mockResolvedValue(ranked);
    await render(false, 8);
    expect(rows().map((row) => row.querySelector("[title^='/synthetic/']")?.textContent).slice(0, 3))
      .toEqual(["/synthetic/b/dawn copy.mp3", "/synthetic/a/dawn.mp3", "/synthetic/a/dawn.aiff"]);
    // Nothing in that group is ticked any more; the other group keeps its ticks.
    expect(ticks()).toEqual([false, false, false, false, true, true]);
    expect(host.querySelector("footer")?.textContent).toContain("2 ticked (25 MB)");
  });
});

describe("select all lowest quality", () => {
  it("ticks every track but the best of each group, in place of ticks made by hand", async () => {
    await render();
    act(() => boxes()[0]!.click());
    act(() => button(SELECT).click());
    expect(ticks()).toEqual([false, true, true, false, true, true]);
    expect(host.querySelector("footer")?.textContent).toContain("4 ticked (49 MB)");
    await settle();
  });

  it("compares only the groups with files of equal size, and marks the exact copies without changing a tick", async () => {
    stub.duplicateExactCopies.mockResolvedValue([["12", "13"]]);
    await render();
    act(() => button(SELECT).click());
    await settle();
    // The second group has no two files of one size on the disk.
    expect(stub.duplicateExactCopies).toHaveBeenCalledTimes(1);
    expect(stub.duplicateExactCopies).toHaveBeenCalledWith(["11", "12", "13"]);
    expect(rows().map((row) => row.textContent?.includes("Exact copy"))).toEqual([false, true, true, false, false, false]);
    const mark = [...host.querySelectorAll<HTMLElement>("[title]")].find((item) => item.textContent === "Exact copy");
    expect(mark?.title).toContain("identical, byte for byte");
    // Both copies rank below the AIFF, so both stay ticked.
    expect(ticks()).toEqual([false, true, true, false, true, true]);
    expect(rows()).toHaveLength(6);

    // A group that was compared is not read again.
    act(() => button(SELECT).click());
    await settle();
    expect(stub.duplicateExactCopies).toHaveBeenCalledTimes(1);
  });

  it("says how far the comparison is while it runs", async () => {
    let answer: (sets: string[][]) => void = () => undefined;
    stub.duplicateExactCopies.mockReturnValue(new Promise<string[][]>((resolve) => { answer = resolve; }));
    await render();
    act(() => button(SELECT).click());
    await settle();
    expect(host.querySelector("[role=status]")?.textContent).toBe("Comparing files 1 of 1…");
    answer([]);
    await settle();
    expect(host.querySelector("[role=status]")?.textContent).toBe("");
  });

  it("marks nothing when a comparison fails, and tries again on the next click", async () => {
    stub.duplicateExactCopies.mockRejectedValue(new Error("The file could not be read."));
    await render();
    act(() => button(SELECT).click());
    await settle();
    expect(host.textContent).not.toContain("Exact copy");
    expect(ticks()).toEqual([false, true, true, false, true, true]);
    act(() => button(SELECT).click());
    await settle();
    expect(stub.duplicateExactCopies).toHaveBeenCalledTimes(2);
  });

  it("stops comparing once the screen is closed", async () => {
    const two = list();
    two.groups[1]!.tracks[1]!.sizeBytes = 30 * MB;
    stub.allDuplicates.mockResolvedValue(two);
    let answer: (sets: string[][]) => void = () => undefined;
    stub.duplicateExactCopies.mockReturnValueOnce(new Promise<string[][]>((resolve) => { answer = resolve; }));
    await render();
    act(() => button(SELECT).click());
    await settle();
    expect(stub.duplicateExactCopies).toHaveBeenCalledTimes(1);
    act(() => root.unmount());
    answer([]);
    await settle();
    expect(stub.duplicateExactCopies).toHaveBeenCalledTimes(1);
  });
});

describe("DELETE SELECTED PERMANENTLY", () => {
  const removed = (over: Partial<RemovedDuplicates> = {}): RemovedDuplicates => ({
    generation: 8, removed: 0, deleted: [], kept: [], failed: [], ...over,
  });

  it("is greyed with the reason while nothing is ticked", async () => {
    await render();
    expect(button(DELETE).disabled).toBe(true);
    expect(button(DELETE).title).toBe("Tick at least one track first.");
    act(() => boxes()[1]!.click());
    expect(button(DELETE).disabled).toBe(false);
  });

  it("is greyed with the reason while the library is read-only", async () => {
    await render(true);
    act(() => boxes()[1]!.click());
    expect(button(DELETE).disabled).toBe(true);
    expect(button(DELETE).title).toBe("The library is read-only, so nothing can be deleted.");
    act(() => button(DELETE).click());
    await settle();
    expect(stub.edits.duplicatesDeletePreview).not.toHaveBeenCalled();
    expect(stub.confirm).not.toHaveBeenCalled();
  });

  it("is greyed with the reason while a delete is being asked about", async () => {
    let answer: (yes: boolean) => void = () => undefined;
    stub.confirm.mockReturnValue(new Promise<boolean>((resolve) => { answer = resolve; }));
    await render();
    act(() => boxes()[1]!.click());
    act(() => button(DELETE).click());
    await settle();
    expect(button(DELETE).disabled).toBe(true);
    expect(button(DELETE).title).toBe("A delete is already running.");
    expect(button(SELECT).disabled).toBe(true);
    answer(false);
    await settle();
    expect(button(DELETE).disabled).toBe(false);
    expect(stub.edits.removeDuplicatesAndDeleteFiles).not.toHaveBeenCalled();
  });

  it("asks once, with the number of tracks and the size in GB, before anything is deleted", async () => {
    stub.edits.duplicatesDeletePreview.mockResolvedValue({ tracks: 4, files: 3, bytes: Math.round(1.8 * GB), kept: 1 });
    stub.confirm.mockResolvedValue(false);
    await render();
    act(() => button(SELECT).click());
    await settle();
    act(() => button(DELETE).click());
    await settle();
    expect(stub.edits.duplicatesDeletePreview).toHaveBeenCalledWith(["12", "13", "22", "23"]);
    expect(stub.confirm).toHaveBeenCalledTimes(1);
    const [asked, labels] = stub.confirm.mock.calls[0] as [string, { yes: string; no: string; title: string }];
    expect(asked).toBe(
      "Delete 4 tracks permanently (1.8 GB)? The tracks leave the collection and every playlist. Their files are deleted from the disk for good and do not go to the Recycle Bin or Trash. This can’t be undone. Playlists and cues move to the copy that stays, where it has room for them. 1 file stays on the disk because another track in the collection still uses it. It is not counted in the size.",
    );
    expect(labels).toEqual({ yes: "Delete", no: "Cancel", title: "All Duplicates" });
    // Declined: nothing is removed and the ticks stay.
    expect(stub.edits.removeDuplicatesAndDeleteFiles).not.toHaveBeenCalled();
    expect(spies.onWrote).not.toHaveBeenCalled();
    expect(ticks()).toEqual([false, true, true, false, true, true]);
  });

  it("asks with the size in MB below 1 GB, and about one track in the singular", async () => {
    stub.confirm.mockResolvedValue(false);
    await render();
    act(() => boxes()[1]!.click());
    act(() => button(DELETE).click());
    await settle();
    expect((stub.confirm.mock.calls[0] as [string])[0]).toContain("Delete 1 track permanently (12 MB)?");
  });

  it("removes the ticked tracks, says what was deleted and what was kept, and reads the list again", async () => {
    stub.edits.duplicatesDeletePreview.mockResolvedValue({ tracks: 4, files: 3, bytes: 37 * MB, kept: 1 });
    stub.edits.removeDuplicatesAndDeleteFiles.mockResolvedValue(removed({
      removed: 4,
      deleted: ["/synthetic/b/dawn copy.mp3", "/synthetic/a/dusk.wav", "/synthetic/gone/dusk.m4a"],
      kept: ["/synthetic/a/dawn.mp3"],
    }));
    await render();
    act(() => button(SELECT).click());
    await settle();
    const after = list();
    after.groups.splice(1, 1);
    after.groups[0]!.tracks.splice(2, 1);
    stub.allDuplicates.mockResolvedValue(after);
    act(() => button(DELETE).click());
    await settle();

    expect(stub.edits.removeDuplicatesAndDeleteFiles).toHaveBeenCalledTimes(1);
    // Each with the best copy left in its group, which takes over its playlists and cues.
    expect(stub.edits.removeDuplicatesAndDeleteFiles).toHaveBeenCalledWith([
      { track: "12", keep: "11" }, { track: "13", keep: "11" }, { track: "22", keep: "21" }, { track: "23", keep: "21" },
    ]);
    const status = "Removed 4 tracks from the collection and deleted 3 files. 1 file was not deleted.";
    expect(spies.onWrote).toHaveBeenCalledWith(status);
    expect(host.querySelector("[role=status]")?.textContent).toBe(status);
    expect(stub.tell).toHaveBeenCalledTimes(1);
    const [box, title] = stub.tell.mock.calls[0] as [string, string];
    expect(title).toBe("All Duplicates");
    expect(box).toContain("/synthetic/a/dawn.mp3: Another track in the collection still uses this file, so it was kept.");
    expect(spies.onFailed).not.toHaveBeenCalled();
    // Read again: the tracks that went are gone, and the tick on the one that stayed survives.
    expect(rows()).toHaveLength(2);
    expect(ticks()).toEqual([false, true]);
    expect(button(DELETE).disabled).toBe(false);
  });

  it("warns when a whole group is ticked, and then names no copy that stays", async () => {
    stub.edits.removeDuplicatesAndDeleteFiles.mockResolvedValue(removed({ removed: 4 }));
    await render();
    // The first group without its second copy, and all of the second group.
    for (const row of [0, 2, 3, 4, 5]) act(() => boxes()[row]!.click());
    act(() => button(DELETE).click());
    await settle();
    expect((stub.confirm.mock.calls[0] as [string])[0]).toContain(
      "Playlists and cues move to the copy that stays, where it has room for them. Where every copy in a group is ticked, no copy stays and its playlists and cues are lost.",
    );
    expect(stub.edits.removeDuplicatesAndDeleteFiles).toHaveBeenCalledWith([
      { track: "11", keep: "12" }, { track: "13", keep: "12" },
      { track: "21", keep: null }, { track: "22", keep: null }, { track: "23", keep: null },
    ]);
  });

  it("shows no message box when every file was deleted", async () => {
    stub.edits.removeDuplicatesAndDeleteFiles.mockResolvedValue(removed({ removed: 1, deleted: ["/synthetic/a/dawn.mp3"] }));
    await render();
    act(() => boxes()[1]!.click());
    act(() => button(DELETE).click());
    await settle();
    expect(spies.onWrote).toHaveBeenCalledWith("Removed 1 track from the collection and deleted 1 file.");
    expect(stub.tell).not.toHaveBeenCalled();
  });

  it("names a file that could not be deleted, with the backend's reason", async () => {
    stub.edits.removeDuplicatesAndDeleteFiles.mockResolvedValue(removed({
      removed: 1,
      failed: [{ path: "/synthetic/a/dawn.mp3", reason: "Access is denied." }],
    }));
    await render();
    act(() => boxes()[1]!.click());
    act(() => button(DELETE).click());
    await settle();
    expect(spies.onWrote).toHaveBeenCalledWith("Removed 1 track from the collection and deleted 0 files. 1 file was not deleted.");
    expect((stub.tell.mock.calls[0] as [string])[0]).toContain("/synthetic/a/dawn.mp3: Access is denied.");
  });

  it("reports a delete the backend refused and removes nothing", async () => {
    stub.edits.removeDuplicatesAndDeleteFiles.mockRejectedValue(new Error("rekordbox is running. Quit it before making changes."));
    await render();
    act(() => boxes()[1]!.click());
    act(() => button(DELETE).click());
    await settle();
    expect(spies.onFailed).toHaveBeenCalledWith("rekordbox is running. Quit it before making changes.");
    expect(spies.onWrote).not.toHaveBeenCalled();
    expect(stub.tell).not.toHaveBeenCalled();
    expect(rows()).toHaveLength(6);
    expect(button(DELETE).disabled).toBe(false);
  });

  it("says what the first slice did when the second one fails", async () => {
    // One group of 151 files of different sizes: 150 are ticked, which is two slices.
    stub.allDuplicates.mockResolvedValue({
      generation: 7,
      groups: [{
        title: "Synthetic Many",
        artist: "Test Artist B",
        tracks: Array.from({ length: 151 }, (_, index) => track(`m${index}`, { sizeBytes: MB + index })),
      }],
    });
    stub.edits.duplicatesDeletePreview.mockResolvedValue({ tracks: 150, files: 150, bytes: 150 * MB, kept: 0 });
    stub.edits.removeDuplicatesAndDeleteFiles
      .mockResolvedValueOnce(removed({ removed: 100, deleted: Array.from({ length: 100 }, (_, index) => `/synthetic/m${index + 1}.mp3`) }))
      .mockRejectedValueOnce(new Error("The library is locked."));
    await render();
    act(() => button(SELECT).click());
    await settle();
    act(() => button(DELETE).click());
    await settle();
    expect(stub.edits.removeDuplicatesAndDeleteFiles).toHaveBeenCalledTimes(2);
    expect(spies.onWrote).toHaveBeenCalledTimes(1);
    const told = (stub.tell.mock.calls[0] as [string])[0];
    expect(told).toContain("100 tracks");
    expect(told).toContain("The run then failed");
    expect(spies.onFailed).toHaveBeenCalledWith("The library is locked.");
  });

  it("does not ask when the ticked tracks have already left the collection", async () => {
    stub.edits.duplicatesDeletePreview.mockResolvedValue({ tracks: 0, files: 0, bytes: 0, kept: 0 });
    await render();
    act(() => boxes()[1]!.click());
    act(() => button(DELETE).click());
    await settle();
    expect(stub.confirm).not.toHaveBeenCalled();
    expect(spies.onFailed).toHaveBeenCalledWith("The ticked tracks are no longer in the collection.");
  });

  it("stops between two slices when the screen is closed, and still says what the first slice did", async () => {
    // One group of 151 files of different sizes: 150 are ticked, which is two slices.
    const many: DuplicateList = {
      generation: 7,
      groups: [{
        title: "Synthetic Many",
        artist: "Test Artist B",
        tracks: Array.from({ length: 151 }, (_, index) => track(`m${index}`, { sizeBytes: MB + index })),
      }],
    };
    stub.allDuplicates.mockResolvedValue(many);
    stub.edits.duplicatesDeletePreview.mockResolvedValue({ tracks: 150, files: 150, bytes: 150 * MB, kept: 0 });
    let answer: (slice: RemovedDuplicates) => void = () => undefined;
    stub.edits.removeDuplicatesAndDeleteFiles.mockReturnValue(new Promise<RemovedDuplicates>((resolve) => { answer = resolve; }));
    await render();
    expect(rows()).toHaveLength(151);
    act(() => button(SELECT).click());
    await settle();
    expect(stub.duplicateExactCopies).not.toHaveBeenCalled();
    act(() => button(DELETE).click());
    await settle();
    expect(stub.edits.removeDuplicatesAndDeleteFiles).toHaveBeenCalledTimes(1);
    expect((stub.edits.removeDuplicatesAndDeleteFiles.mock.calls[0] as [DuplicateRemoval[]])[0]).toHaveLength(100);
    expect(host.querySelector("[role=status]")?.textContent).toBe("Deleting 0 of 150…");

    act(() => root.unmount());
    answer(removed({ removed: 100, deleted: Array.from({ length: 100 }, (_, index) => `/synthetic/m${index + 1}.mp3`) }));
    await settle();
    expect(stub.edits.removeDuplicatesAndDeleteFiles).toHaveBeenCalledTimes(1);
    expect(spies.onWrote).toHaveBeenCalledWith("Stopped: removed 100 tracks from the collection and deleted 100 files.");
  });
});

describe("against the app's mock backend", () => {
  type Page = { __confirmed?: string[]; __confirmAnswer?: boolean; __told?: string[] };
  const page = () => window as unknown as Page;

  beforeEach(() => {
    delete page().__confirmed;
    delete page().__confirmAnswer;
    delete page().__told;
    __setBackend(createMockBackend({ trackCount: 20 }));
  });

  it("lists the mock's groups, marks its exact copies and deletes what is ticked", async () => {
    await render();
    expect(host.querySelectorAll("section")).toHaveLength(3);
    expect(rows()).toHaveLength(10);

    // One of the two tracks on the same file: the file stays, and is not in the size.
    act(() => boxes()[9]!.click());
    act(() => button(DELETE).click());
    await settle();
    expect(page().__confirmed?.[0]).toContain("Delete 1 track permanently (0.0 MB)?");
    expect(page().__confirmed?.[0]).toContain("1 file stays on the disk because another track in the collection still uses it.");
    expect(spies.onWrote).toHaveBeenLastCalledWith("Removed 1 track from the collection and deleted 0 files. 1 file was not deleted.");
    expect(page().__told?.[0]).toContain("Another track in the collection still uses this file, so it was kept.");
    expect(rows()).toHaveLength(9);

    act(() => button(SELECT).click());
    await settle();
    expect(ticks()).toEqual([false, true, true, true, false, true, true, false, true]);
    // The two MP3 files of one size in the first group.
    expect(rows().map((row) => row.textContent?.includes("Exact copy")))
      .toEqual([false, false, true, true, false, false, false, false, false]);

    act(() => button(DELETE).click());
    await settle();
    // The missing M4A has no file to delete: five files, 189 MB.
    expect(page().__confirmed?.[1]).toContain("Delete 6 tracks permanently (189 MB)?");
    expect(spies.onWrote).toHaveBeenLastCalledWith("Removed 6 tracks from the collection and deleted 5 files.");
    expect(host.textContent).toContain("No duplicates.");
    expect(rows()).toHaveLength(0);
  });
});
