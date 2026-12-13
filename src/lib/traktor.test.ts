import { afterEach, expect, it, vi } from "vitest";
import { __setBackend } from "@/ipc/client";
import type { Backend, TraktorExportReport, TraktorImportReport } from "@/ipc/types";
import {
  exportTraktorSummary, importTraktorCollection, importTraktorSummary, reportDetails, writeIntoTraktor, writeTraktorSummary,
} from "./traktor";

afterEach(() => {
  __setBackend(null);
});

const importReport: TraktorImportReport = {
  imported: 2, existing: 1, skipped: [], fieldsFilled: 4, cuesAdded: 3, loopsAdded: 1, cuesAlreadyThere: 5,
  hotCuesAsMemory: 0, foldersCreated: 1, playlistsCreated: 2, playlistTracksAdded: 0, smartListsSkipped: [],
  gridsNotImported: 2, autoGridCuesSkipped: 0, tracks: [],
};

const exportReport: TraktorExportReport = {
  tracks: 120, withGrid: 98, hotCuesAsMemory: 0, playlists: 7, skipped: [],
  tracksAdded: 0, tracksUpdated: 0, playlistsAdded: 0, playlistsUpdated: 0, backup: null,
};

const t = (text: string, values: Readonly<Record<string, string | number>> = {}) =>
  Object.entries(values).reduce((out, [name, value]) => out.replaceAll(`{${name}}`, String(value)), text);

it("summarises an import through the translator, singular and plural", () => {
  expect(importTraktorSummary(t, importReport))
    .toBe("2 tracks imported, 1 already here, 4 fields filled, 3 cues added, 1 loop added, 2 playlists.");
  expect(importTraktorSummary(t, { ...importReport, imported: 1, existing: 0, skipped: ["a"], fieldsFilled: 1, cuesAdded: 1, loopsAdded: 2, playlistsCreated: 1, playlistTracksAdded: 3 }))
    .toBe("1 track imported, 1 skipped, 1 field filled, 1 cue added, 2 loops added, 1 playlist, 3 tracks added to playlists.");
  const seen: string[] = [];
  importTraktorSummary((text) => { seen.push(text); return text; }, importReport);
  expect(seen).toContain("{count} tracks imported");
});

it("summarises an export through the translator, singular and plural", () => {
  expect(exportTraktorSummary(t, exportReport)).toBe("Wrote 120 tracks (98 with a beat grid) for Traktor. 7 playlists written.");
  expect(exportTraktorSummary(t, { ...exportReport, tracks: 1, withGrid: 1, playlists: 1, skipped: ["x"], hotCuesAsMemory: 1 }))
    .toBe("Wrote 1 track (1 with a beat grid) for Traktor. 1 playlist written. 1 track skipped. 1 hot cue beyond H became a memory cue.");
  expect(exportTraktorSummary(t, { ...exportReport, skipped: ["x", "y"], hotCuesAsMemory: 2 }))
    .toBe("Wrote 120 tracks (98 with a beat grid) for Traktor. 7 playlists written. 2 tracks skipped. 2 hot cues beyond H became memory cues.");
});

it("summarises a write into the Traktor collection with its playlists and memory cues", () => {
  const written = { ...exportReport, tracksUpdated: 100, tracksAdded: 20, backup: "B.nml" };
  expect(writeTraktorSummary(t, written))
    .toBe("Updated 100 and added 20 tracks in the Traktor collection. Backup: B.nml");
  expect(writeTraktorSummary(t, { ...written, playlistsUpdated: 5, playlistsAdded: 2, hotCuesAsMemory: 3 }))
    .toBe("Updated 100 and added 20 tracks in the Traktor collection. Backup: B.nml "
      + "Updated 5 and added 2 playlists. 3 hot cues beyond H became memory cues.");
  expect(writeTraktorSummary(t, { ...written, hotCuesAsMemory: 1 }))
    .toBe("Updated 100 and added 20 tracks in the Traktor collection. Backup: B.nml 1 hot cue beyond H became a memory cue.");
});

it("reports moved hot cues, unimported grids and AutoGrid cues after an import even when nothing was skipped", async () => {
  const tell = vi.fn((_text: string, _title?: string) => Promise.resolve());
  __setBackend({
    onImportProgress: () => () => {},
    importTraktor: () => Promise.resolve({ ...importReport, hotCuesAsMemory: 1, autoGridCuesSkipped: 4 }),
    tell,
  } as unknown as Backend);

  await importTraktorCollection(t, () => {}, () => Promise.resolve());

  expect(tell).toHaveBeenCalledWith(
    "Hot cues moved to memory cues because their slot was taken: 1\nTraktor beat grids not imported (analysis sets the grid): 2"
      + "\nTraktor's automatic AutoGrid cues skipped: 4",
    "Import Traktor collection",
  );
});

it("opens no import report when nothing was skipped or changed", async () => {
  const tell = vi.fn((_text: string, _title?: string) => Promise.resolve());
  __setBackend({
    onImportProgress: () => () => {},
    importTraktor: () => Promise.resolve({ ...importReport, gridsNotImported: 0 }),
    tell,
  } as unknown as Backend);

  await importTraktorCollection(t, () => {}, () => Promise.resolve());

  expect(tell).not.toHaveBeenCalled();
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

  await writeIntoTraktor(t, (note) => notes.push(note));

  expect(chooseTraktorCollection).toHaveBeenCalledWith("C:\\Traktor 4.2.0\\collection.nml");
  expect(confirm).toHaveBeenCalledWith(
    "Write the rbxport collection into C:\\Traktor 4.2.0\\collection.nml? Traktor must be closed. A backup is saved first in Backup/rbxtrakt next to it.",
    { yes: "Write", no: "Cancel", title: "Write into Traktor collection" },
  );
  expect(writeTraktorCollection).not.toHaveBeenCalled();
  expect(notes.at(-1)).toBeNull();
});
