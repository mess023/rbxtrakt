import { describe, expect, it } from "vitest";

import type { ImportReport } from "@/ipc/types";
import { addRemovedFiles, importInSlices, removalQuestion, removedFilesReport, removeInSlices, type RemovedFilesSofar } from "./bulkJobs";

const ids = (n: number, prefix = "t") => Array.from({ length: n }, (_, i) => `${prefix}${i}`);

/**
 * A stand-in library: each call is applied whole or not at all, as one
 * transaction is, so what it holds after a stop can be checked.
 */
function library(held: readonly string[] = []) {
  const tracks = new Set(held);
  const calls: string[][] = [];
  return {
    tracks,
    calls,
    importSlice: (paths: string[]): Promise<ImportReport> => {
      calls.push(paths);
      const report: ImportReport = { imported: 0, skipped: [], tracks: [], existing: [] };
      for (const path of paths) {
        if (path.endsWith(".txt")) report.skipped.push(`${path}: not audio`);
        else if (tracks.has(path)) report.existing.push({ id: path, title: path });
        else {
          tracks.add(path);
          report.imported += 1;
          report.tracks.push({ id: path, title: path });
        }
      }
      return Promise.resolve(report);
    },
    remove: (slice: string[]): Promise<number> => {
      calls.push(slice);
      for (const id of slice) tracks.delete(id);
      return Promise.resolve(slice.length);
    },
  };
}

describe("removeInSlices", () => {
  it("removes 495 tracks in slices of 100 and reports each", async () => {
    const lib = library(ids(495));
    const seen: number[] = [];
    const removed = await removeInSlices(ids(495), lib.remove, new AbortController().signal, (n) => seen.push(n));
    expect(removed).toBe(495);
    expect(lib.calls.map((c) => c.length)).toEqual([100, 100, 100, 100, 95]);
    expect(seen).toEqual([100, 200, 300, 400, 495]);
    expect(lib.tracks.size).toBe(0);
  });

  it("stops between slices: the slices before are removed whole, the rest are untouched", async () => {
    const all = ids(495);
    const lib = library(all);
    const stop = new AbortController();
    const removed = await removeInSlices(all, lib.remove, stop.signal, (n) => { if (n === 200) stop.abort(); });
    expect(removed).toBe(200);
    expect(lib.calls).toHaveLength(2);
    expect([...lib.tracks]).toEqual(all.slice(200));
  });

  it("throws on a failed slice and keeps the count of the slices that landed", async () => {
    const lib = library(ids(300));
    let calls = 0;
    let removed = 0;
    const failing = (slice: string[]) => (++calls === 2 ? Promise.reject(new Error("locked")) : lib.remove(slice));
    await expect(removeInSlices(ids(300), failing, new AbortController().signal, (n) => { removed = n; }))
      .rejects.toThrow("locked");
    expect(removed).toBe(100);
    expect(lib.tracks.size).toBe(200);
  });
});

describe("Remove from Collection and Delete File", () => {
  it("adds up the slices, and says what went beyond the selection and which files stayed, with why", () => {
    const files: RemovedFilesSofar = { removed: 0, extra: [], deleted: [], failed: [] };
    // Two selected tracks a slice. The first call also took out t9, which was
    // not selected, and t2, which the second slice was still to send: each
    // used the same file as a track of the first slice.
    addRemovedFiles(files, {
      generation: 1,
      removed: 4,
      extra: ["t9", "t2"],
      deleted: ["D:/a/a.mp3"],
      failed: [{ path: "D:/a/c.mp3", reason: "The file was already gone." }],
    });
    addRemovedFiles(files, {
      generation: 2,
      removed: 1,
      extra: [],
      deleted: ["D:/a/b.mp3"],
      failed: [{ path: "D:/a/d.mp3", reason: "The file is in use, so it could not be deleted." }],
    });
    expect(files).toEqual({
      removed: 5,
      extra: ["t9", "t2"],
      deleted: ["D:/a/a.mp3", "D:/a/b.mp3"],
      failed: [
        { path: "D:/a/c.mp3", reason: "The file was already gone." },
        { path: "D:/a/d.mp3", reason: "The file is in use, so it could not be deleted." },
      ],
    });
    // t2 was selected, so only t9 went beyond the selection.
    const done = "Removed 5 tracks from the collection and deleted 2 files. 1 was not selected: it used the same file as a selected one.";
    expect(removedFilesReport(files, ["t0", "t1", "t2", "t3"], false)).toEqual({
      status: `${done} 2 files were not deleted.`,
      details: [
        done,
        "2 files were not deleted:",
        "D:/a/c.mp3: The file was already gone.",
        "D:/a/d.mp3: The file is in use, so it could not be deleted.",
      ].join("\n"),
    });
    // Every file deleted leaves nothing to list, and a stop part-way says so.
    const stopped: RemovedFilesSofar = { removed: 3, extra: ["t8", "t9"], deleted: ["D:/a/a.mp3"], failed: [] };
    expect(removedFilesReport(stopped, ["t0", "t1"], true)).toEqual({
      status: "Stopped: removed 3 tracks from the collection and deleted 1 file. 2 were not selected: they used the same file as a selected one.",
      details: null,
    });
    // One track whose file stayed, and nothing beyond the selection: one of
    // each is said in the singular, with no word about the selection.
    const one: RemovedFilesSofar = {
      removed: 1,
      extra: [],
      deleted: [],
      failed: [{ path: "D:/a/c.mp3", reason: "The file was already gone." }],
    };
    expect(removedFilesReport(one, ["t0"], false)).toEqual({
      status: "Removed 1 track from the collection and deleted 0 files. 1 file was not deleted.",
      details: [
        "Removed 1 track from the collection and deleted 0 files.",
        "1 file was not deleted:",
        "D:/a/c.mp3: The file was already gone.",
      ].join("\n"),
    });
    // The question asked first names how many more tracks go, says nothing
    // of them when there are none, and only that some may when that could
    // not be counted.
    expect(removalQuestion(1, 0)).toBe(
      "Remove 1 track from the collection and delete its file from the disk? The track leaves the collection and every playlist. The file is deleted for good and does not go to the Recycle Bin or Trash. This can’t be undone.",
    );
    const three = "Remove 3 tracks from the collection and delete their files from the disk? The tracks leave the collection and every playlist. The files are deleted for good and do not go to the Recycle Bin or Trash. This can’t be undone.";
    expect(removalQuestion(3, 1)).toBe(`${three} 1 other track in the collection uses the same file and is removed too.`);
    expect(removalQuestion(3, 2)).toBe(`${three} 2 other tracks in the collection use the same file and are removed too.`);
    expect(removalQuestion(3, null)).toBe(`${three} Other tracks in the collection that use the same file are removed too.`);
  });
});

describe("importInSlices", () => {
  it("adds up every slice and keeps held files as the tracks they stand for", async () => {
    const files = [...ids(150, "a"), "notes.txt", "held"];
    const lib = library(["held"]);
    const done = await importInSlices(files, lib.importSlice, new AbortController().signal);
    expect(done).toMatchObject({ reached: 152, imported: 150, skipped: ["notes.txt: not audio"], existing: 1 });
    expect(done.ids).toEqual([...ids(150, "a"), "held"]);
    expect(done.tracks).toHaveLength(150);
  });

  it("stops between slices, and a second run takes up exactly what the first left", async () => {
    const files = ids(495, "f");
    const lib = library();
    const stop = new AbortController();
    const reached: number[] = [];
    const first = await importInSlices(files, lib.importSlice, stop.signal, (n) => {
      reached.push(n);
      if (n === 300) stop.abort();
    });
    expect(reached).toEqual([100, 200, 300]);
    expect(first).toMatchObject({ reached: 300, imported: 300 });
    expect(lib.tracks.size).toBe(300);

    const again = await importInSlices(files, lib.importSlice, new AbortController().signal);
    expect(again).toMatchObject({ reached: 495, imported: 195, existing: 300 });
    expect(again.ids).toEqual(files);
  });

  it("does nothing once stopped before the first slice", async () => {
    const lib = library();
    const stop = new AbortController();
    stop.abort();
    const done = await importInSlices(ids(10), lib.importSlice, stop.signal);
    expect(done.reached).toBe(0);
    expect(lib.calls).toEqual([]);
  });
});
