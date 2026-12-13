import { afterEach, expect, it, vi } from "vitest";
import { __setBackend } from "@/ipc/client";
import type { Backend, TraktorExportReport, TraktorImportReport } from "@/ipc/types";
import { exportTraktorSummary, importTraktorSummary, reportDetails, writeIntoTraktor } from "./traktor";

afterEach(() => {
  __setBackend(null);
});

const importReport: TraktorImportReport = {
  imported: 2, existing: 1, skipped: [], fieldsFilled: 4, cuesAdded: 3, loopsAdded: 1, cuesAlreadyThere: 5,
  hotCuesAsMemory: 0, foldersCreated: 1, playlistsCreated: 2, playlistTracksAdded: 0, smartListsSkipped: [],
  gridsNotImported: 2, tracks: [],
};

const exportReport: TraktorExportReport = {
  tracks: 120, withGrid: 98, hotCuesAsMemory: 0, playlists: 7, skipped: [],
  tracksAdded: 0, tracksUpdated: 0, playlistsAdded: 0, playlistsUpdated: 0, backup: null,
};

it("summarises an import", () => {
  expect(importTraktorSummary(importReport))
    .toBe("2 tracks imported, 1 already here, 4 fields filled, 3 cues, 1 loop, 2 playlists.");
  expect(importTraktorSummary({ ...importReport, imported: 1, existing: 0, skipped: ["a"], fieldsFilled: 0, cuesAdded: 0, loopsAdded: 0, playlistsCreated: 0, playlistTracksAdded: 3 }))
    .toBe("1 track imported, 1 skipped, 0 playlists, 3 tracks added to playlists.");
});

it("summarises an export", () => {
  expect(exportTraktorSummary(exportReport)).toBe("Wrote 120 tracks (98 with a beat grid) and 7 playlists for Traktor.");
  expect(exportTraktorSummary({ ...exportReport, skipped: ["x"], hotCuesAsMemory: 2 }))
    .toBe("Wrote 120 tracks (98 with a beat grid) and 7 playlists for Traktor. 1 track skipped. 2 hot cues beyond H became memory cues.");
});

it("lists at most twenty skipped tracks", () => {
  const skipped = Array.from({ length: 23 }, (_, i) => `Track ${i}: not there`);
  const lines = reportDetails(skipped, ["Smart playlist not imported: Smart"]).split("\n");
  expect(lines).toHaveLength(22);
  expect(lines[19]).toBe("Track 19: not there");
  expect(lines[20]).toBe("…and 3 more");
  expect(lines[21]).toBe("Smart playlist not imported: Smart");
  expect(reportDetails(["one"], [])).toBe("one");
});

it("asks before writing into the Traktor collection and writes nothing on Cancel", async () => {
  const confirm = vi.fn((_message: string, _labels?: { yes: string; no: string; title?: string }) => Promise.resolve(false));
  const writeTraktorCollection = vi.fn((_path: string) => Promise.resolve(exportReport));
  const chooseTraktorCollection = vi.fn((defaultPath: string | null) => Promise.resolve(defaultPath));
  __setBackend({
    onImportProgress: () => () => {},
    traktorDefaultCollection: () => Promise.resolve({ path: "C:\\Traktor 4.2.0\\collection.nml", version: "4.2.0" }),
    chooseTraktorCollection,
    confirm,
    writeTraktorCollection,
  } as unknown as Backend);
  const notes: ({ text: string; failed: boolean } | null)[] = [];
  const t = (text: string, values: Readonly<Record<string, string | number>> = {}) =>
    Object.entries(values).reduce((out, [name, value]) => out.replaceAll(`{${name}}`, String(value)), text);

  await writeIntoTraktor(t, (note) => notes.push(note));

  expect(chooseTraktorCollection).toHaveBeenCalledWith("C:\\Traktor 4.2.0\\collection.nml");
  expect(confirm).toHaveBeenCalledWith(
    "Write the rbxport collection into C:\\Traktor 4.2.0\\collection.nml? Traktor must be closed. A backup is saved first in Backup/rbxtrakt next to it.",
    { yes: "Write", no: "Cancel", title: "Write into Traktor collection" },
  );
  expect(writeTraktorCollection).not.toHaveBeenCalled();
  expect(notes.at(-1)).toBeNull();
});
