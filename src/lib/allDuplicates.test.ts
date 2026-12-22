import { describe, expect, it } from "vitest";

import type { AllDuplicateGroup, AllDuplicateTrack, DuplicateRemoval } from "@/ipc/types";
import {
  addRemovedDuplicates, allButBest, deleteQuestion, formatSize, groupKey, keepListed, needsByteComparison, qualityOf,
  removalsOf, removedDuplicatesFiles, tickedTotals, type RemovedDuplicatesSofar,
} from "./allDuplicates";
import { removedFilesReport } from "./bulkJobs";

const MB = 1024 ** 2;
const GB = 1024 ** 3;

/** A synthetic track: an invented path, a 320 kbps MP3 unless told otherwise. */
const track = (id: string, over: Partial<AllDuplicateTrack> = {}): AllDuplicateTrack => ({
  id,
  path: `/synthetic/${id}.mp3`,
  format: "MP3",
  lossless: false,
  bitDepth: 0,
  sampleRate: 44100,
  bitrate: 320,
  durationSec: 200,
  sizeBytes: 8 * MB,
  present: true,
  complete: true,
  ...over,
});

const group = (...tracks: AllDuplicateTrack[]): AllDuplicateGroup => ({
  title: "Synthetic Title",
  artist: "Synthetic Artist",
  tracks,
});

/** Fills a template's placeholders and translates nothing, as the app does in English. */
const t = (text: string, values: Readonly<Record<string, string | number>> = {}): string =>
  Object.entries(values).reduce((said, [name, value]) => said.replaceAll(`{${name}}`, String(value)), text);

describe("allButBest", () => {
  it("ticks every track of every group except the first, the best", () => {
    const groups = [group(track("a1"), track("a2"), track("a3")), group(track("b1"), track("b2"))];
    expect([...allButBest(groups)]).toEqual(["a2", "a3", "b2"]);
  });

  it("leaves the top one of several exact copies unticked", () => {
    // Identical in every field: the backend's order is all that tells them apart.
    const copies = group(track("top"), track("second"), track("third"));
    const ticked = allButBest([copies]);
    expect(ticked.has("top")).toBe(false);
    expect([...ticked]).toEqual(["second", "third"]);
  });

  it("ticks nothing when nothing is listed", () => {
    expect(allButBest([]).size).toBe(0);
  });
});

describe("keepListed", () => {
  const groups = [group(track("a1"), track("a2")), group(track("b1"), track("b2"))];

  it("keeps a tick only on a track that is still listed", () => {
    const before = [group(track("a1"), track("a2"), track("gone")), group(track("b1"), track("b2"))];
    expect([...keepListed(new Set(["a2", "gone", "b2"]), groups, before)]).toEqual(["a2", "b2"]);
  });

  it("answers the same set when nothing fell away, a tick on the best copy included", () => {
    const ticked = new Set(["a2", "b1"]);
    expect(keepListed(ticked, groups, groups)).toBe(ticked);
    const none = new Set<string>();
    expect(keepListed(none, groups, groups)).toBe(none);
  });

  it("drops a group's ticks when its best copy is another one now", () => {
    // The first group is ranked anew: the copy that was second is the best.
    const ranked = [group(track("a2"), track("a1")), group(track("b1"), track("b2"))];
    expect([...keepListed(new Set(["a2", "b2"]), ranked, groups)]).toEqual(["b2"]);
    // A better copy that is new to the group counts the same.
    const joined = [group(track("a0"), track("a1"), track("a2")), group(track("b1"), track("b2"))];
    expect([...keepListed(new Set(["a2", "b2"]), joined, groups)]).toEqual(["b2"]);
  });

  it("keeps the ticks a delete did not reach", () => {
    // a2 and a3 were ticked and a2 went; the group's best copy is unchanged.
    const before = [group(track("a1"), track("a2"), track("a3")), group(track("b1"), track("b2"))];
    const after = [group(track("a1"), track("a3")), group(track("b1"), track("b2"))];
    expect([...keepListed(new Set(["a2", "a3", "b2"]), after, before)]).toEqual(["a3", "b2"]);
  });
});

describe("removalsOf", () => {
  const groups = [group(track("a1"), track("a2"), track("a3")), group(track("b1"), track("b2"))];

  it("names the best copy left in the same group as the one that stays", () => {
    expect(removalsOf(groups, allButBest(groups))).toEqual([
      { track: "a2", keep: "a1" }, { track: "a3", keep: "a1" }, { track: "b2", keep: "b1" },
    ]);
    // The best one is ticked by hand: the next one that is not ticked stays.
    expect(removalsOf(groups, new Set(["a1", "a3"]))).toEqual([{ track: "a1", keep: "a2" }, { track: "a3", keep: "a2" }]);
  });

  it("names no copy for a group that is ticked whole", () => {
    expect(removalsOf(groups, new Set(["a3", "b1", "b2"]))).toEqual([
      { track: "a3", keep: "a1" }, { track: "b1", keep: null }, { track: "b2", keep: null },
    ]);
  });

  it("sends nothing for a tick that is not listed", () => {
    expect(removalsOf(groups, new Set(["gone"]))).toEqual([]);
  });
});

describe("needsByteComparison", () => {
  it("is for a group with two files of the same size on the disk", () => {
    expect(needsByteComparison(group(track("a"), track("b")))).toBe(true);
    expect(needsByteComparison(group(track("a", { sizeBytes: 9 * MB }), track("b"), track("c")))).toBe(true);
  });

  it("is not for sizes that differ", () => {
    expect(needsByteComparison(group(track("a", { sizeBytes: 9 * MB }), track("b")))).toBe(false);
  });

  it("is not for a pair of which one file is missing", () => {
    expect(needsByteComparison(group(track("a"), track("b", { present: false })))).toBe(false);
    expect(needsByteComparison(group(track("a", { present: false }), track("b", { present: false })))).toBe(false);
  });
});

describe("groupKey and tickedTotals", () => {
  it("names a group by its track ids in order", () => {
    expect(groupKey(group(track("7"), track("3")))).toBe("7,3");
  });

  it("counts the ticked tracks and sums their sizes", () => {
    const groups = [group(track("a1"), track("a2", { sizeBytes: 3 * MB })), group(track("b1"), track("b2", { sizeBytes: 5 * MB }))];
    expect(tickedTotals(groups, new Set(["a2", "b2", "gone"]))).toEqual({ tracks: 2, bytes: 8 * MB });
    expect(tickedTotals(groups, new Set())).toEqual({ tracks: 0, bytes: 0 });
  });
});

describe("formatSize", () => {
  it("shows GB with one decimal from 1 GB up", () => {
    expect(formatSize(Math.round(1.8 * GB))).toBe("1.8 GB");
    expect(formatSize(GB)).toBe("1.0 GB");
    expect(formatSize(250 * GB)).toBe("250.0 GB");
  });

  it("shows whole MB below 1 GB", () => {
    expect(formatSize(512 * MB)).toBe("512 MB");
    expect(formatSize(10 * MB)).toBe("10 MB");
    expect(formatSize(Math.round(1023.4 * MB))).toBe("1023 MB");
  });

  it("shows one decimal below 10 MB", () => {
    expect(formatSize(Math.round(0.4 * MB))).toBe("0.4 MB");
    expect(formatSize(Math.round(9.94 * MB))).toBe("9.9 MB");
    expect(formatSize(0)).toBe("0.0 MB");
  });

  it("never reads 10.0 MB or 1024 MB where the rounding crosses a switch", () => {
    expect(formatSize(Math.round(9.96 * MB))).toBe("10 MB");
    expect(formatSize(Math.round(1023.6 * MB))).toBe("1.0 GB");
    expect(formatSize(GB - 1)).toBe("1.0 GB");
  });

  it("is blank for a size that is not one", () => {
    expect(formatSize(-1)).toBe("");
    expect(formatSize(Number.NaN)).toBe("");
  });
});

describe("qualityOf", () => {
  it("shows bit depth and sample rate for a lossless file", () => {
    expect(qualityOf(track("a", { lossless: true, bitDepth: 24, sampleRate: 96000, bitrate: 4608 }))).toBe("24-bit / 96 kHz");
    expect(qualityOf(track("a", { lossless: true, bitDepth: 16, sampleRate: 44100, bitrate: 1411 }))).toBe("16-bit / 44.1 kHz");
  });

  it("leaves out the part the library does not know", () => {
    expect(qualityOf(track("a", { lossless: true, bitDepth: 0, sampleRate: 48000 }))).toBe("48 kHz");
    expect(qualityOf(track("a", { lossless: true, bitDepth: 24, sampleRate: 0 }))).toBe("24-bit");
    expect(qualityOf(track("a", { lossless: true, bitDepth: 0, sampleRate: 0 }))).toBe("");
  });

  it("shows the bitrate for a lossy file", () => {
    expect(qualityOf(track("a"))).toBe("320 kbps");
    expect(qualityOf(track("a", { bitrate: 0 }))).toBe("");
  });
});

describe("deleteQuestion", () => {
  const GO = "The tracks leave the collection and every playlist. Their files are deleted from the disk for good and do not go to the Recycle Bin or Trash. This can’t be undone.";
  const MOVE = "Playlists and cues move to the copy that stays, where it has room for them.";
  const LOST = "Where every copy in a group is ticked, no copy stays and its playlists and cues are lost.";
  const MEANS = `${GO} ${MOVE}`;
  /** Every ticked track has a copy that stays. */
  const stays: DuplicateRemoval[] = [{ track: "a2", keep: "a1" }];

  it("asks with the number of tracks and the size in GB", () => {
    expect(deleteQuestion({ tracks: 37, files: 37, bytes: Math.round(1.8 * GB), kept: 0 }, stays, t))
      .toBe(`Delete 37 tracks permanently (1.8 GB)? ${MEANS}`);
  });

  it("asks with the size in MB below 1 GB", () => {
    expect(deleteQuestion({ tracks: 2, files: 2, bytes: 512 * MB, kept: 0 }, stays, t))
      .toBe(`Delete 2 tracks permanently (512 MB)? ${MEANS}`);
  });

  it("asks about one track in the singular", () => {
    expect(deleteQuestion({ tracks: 1, files: 1, bytes: 12 * MB, kept: 0 }, stays, t)).toBe(
      "Delete 1 track permanently (12 MB)? The track leaves the collection and every playlist. Its file is deleted from the disk for good and does not go to the Recycle Bin or Trash. This can’t be undone. Playlists and cues move to the copy that stays, where it has room for them.",
    );
  });

  it("says so when no copy of a group stays to take over its playlists and cues", () => {
    const asked = (removals: DuplicateRemoval[]) => deleteQuestion({ tracks: 2, files: 2, bytes: 512 * MB, kept: 0 }, removals, t);
    expect(asked([{ track: "a1", keep: null }, { track: "a2", keep: null }])).toBe(`Delete 2 tracks permanently (512 MB)? ${GO} ${LOST}`);
    expect(asked([...stays, { track: "b1", keep: null }])).toBe(`Delete 2 tracks permanently (512 MB)? ${GO} ${MOVE} ${LOST}`);
  });

  it("says how many files stay because another track still uses them", () => {
    expect(deleteQuestion({ tracks: 3, files: 2, bytes: 20 * MB, kept: 1 }, stays, t)).toBe(
      `Delete 3 tracks permanently (20 MB)? ${MEANS} 1 file stays on the disk because another track in the collection still uses it. It is not counted in the size.`,
    );
    expect(deleteQuestion({ tracks: 9, files: 5, bytes: 20 * MB, kept: 4 }, stays, t)).toBe(
      `Delete 9 tracks permanently (20 MB)? ${MEANS} 4 files stay on the disk because another track in the collection still uses them. They are not counted in the size.`,
    );
  });
});

describe("the report over several slices", () => {
  const KEPT = "Another track in the collection still uses this file, so it was kept.";

  it("adds each slice's tracks and files to the totals", () => {
    const sofar: RemovedDuplicatesSofar = { removed: 0, deleted: [], kept: [], failed: [] };
    addRemovedDuplicates(sofar, { generation: 2, removed: 2, deleted: ["/synthetic/a.mp3"], kept: ["/synthetic/x.mp3"], failed: [] });
    addRemovedDuplicates(sofar, {
      generation: 3,
      removed: 3,
      deleted: ["/synthetic/b.mp3"],
      kept: [],
      failed: [{ path: "/synthetic/z.mp3", reason: "Access is denied." }],
    });
    expect(sofar).toEqual({
      removed: 5,
      deleted: ["/synthetic/a.mp3", "/synthetic/b.mp3"],
      kept: ["/synthetic/x.mp3"],
      failed: [{ path: "/synthetic/z.mp3", reason: "Access is denied." }],
    });
  });

  it("does not list a file as kept once a later slice deleted it", () => {
    // The first slice kept x because a track of the second slice was on it.
    const sofar: RemovedDuplicatesSofar = {
      removed: 4,
      deleted: ["/synthetic/a.mp3", "/synthetic/x.mp3"],
      kept: ["/synthetic/x.mp3"],
      failed: [],
    };
    expect(removedDuplicatesFiles(sofar, KEPT)).toEqual({
      removed: 4,
      extra: [],
      deleted: ["/synthetic/a.mp3", "/synthetic/x.mp3"],
      failed: [],
    });
  });

  it("knows a kept file a later slice deleted under another spelling of its path", () => {
    // Two ticked tracks on one file, spelled differently, in two slices.
    const sofar: RemovedDuplicatesSofar = {
      removed: 3,
      deleted: ["d:/synthetic/Set/X.flac"],
      kept: ["D:\\Synthetic\\set\\x.flac", "D:\\Synthetic\\y.flac", "d:/synthetic/Y.flac"],
      failed: [],
    };
    expect(removedDuplicatesFiles(sofar, KEPT)).toEqual({
      removed: 3,
      extra: [],
      // Shown as they came, the kept file once.
      deleted: ["d:/synthetic/Set/X.flac"],
      failed: [{ path: "D:\\Synthetic\\y.flac", reason: KEPT }],
    });
  });

  it("lists a file that stayed once, with why, beside the files that failed", () => {
    const sofar: RemovedDuplicatesSofar = {
      removed: 5,
      deleted: ["/synthetic/a.mp3", "/synthetic/b.mp3", "/synthetic/c.mp3"],
      kept: ["/synthetic/y.mp3", "/synthetic/y.mp3"],
      failed: [{ path: "/synthetic/z.mp3", reason: "Access is denied." }],
    };
    const files = removedDuplicatesFiles(sofar, KEPT);
    expect(files.failed).toEqual([
      { path: "/synthetic/z.mp3", reason: "Access is denied." },
      { path: "/synthetic/y.mp3", reason: KEPT },
    ]);
    const said = removedFilesReport(files, ["1", "2", "3", "4", "5"], false);
    expect(said.status).toBe("Removed 5 tracks from the collection and deleted 3 files. 2 files were not deleted.");
    expect(said.details).toContain(`/synthetic/y.mp3: ${KEPT}`);
    expect(said.details).toContain("/synthetic/z.mp3: Access is denied.");
  });

  it("reports a clean delete on the status line alone", () => {
    const files = removedDuplicatesFiles({ removed: 2, deleted: ["/synthetic/a.mp3", "/synthetic/b.mp3"], kept: [], failed: [] }, KEPT);
    expect(removedFilesReport(files, ["1", "2"], false)).toEqual({
      status: "Removed 2 tracks from the collection and deleted 2 files.",
      details: null,
    });
  });
});
