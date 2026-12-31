import { describe, expect, it } from "vitest";

import type { RowDto } from "@/ipc/types";
import {
  addFlow, applyQueueOp, clearPlayed, flowSeeds, flowWanted, followsOrder, markPlayed, moveEntries, nextUnplayed, QUEUE_LIMIT, queueRows, removeEntries, sanitiseQueue, shuffleUnplayed, sortUnplayed, withoutTracks, type QueueEntry,
} from "./playQueue";

const row = (id: string) => ({ id, title: `Title ${id}`, artist: `Artist ${id}` }) as RowDto;
const entry = (id: string, played = false): QueueEntry => ({ id, row: row(`t${id}`), played });
const ids = (entries: readonly QueueEntry[]) => entries.map((e) => e.id);

describe("nextUnplayed", () => {
  it("picks the first entry, top to bottom, that has not been played", () => {
    expect(nextUnplayed([entry("a", true), entry("b"), entry("c")])?.id).toBe("b");
  });

  it("has nothing to pick once every entry is played, or in an empty queue", () => {
    expect(nextUnplayed([entry("a", true), entry("b", true)])).toBeNull();
    expect(nextUnplayed([])).toBeNull();
  });
});

describe("queueRows", () => {
  it("inserts unplayed entries at the drop point, each with its own id, even for the same track", () => {
    const next = queueRows([entry("a"), entry("b")], [row("7"), row("7")], 1);
    expect(next.map((e) => e.row.id)).toEqual(["ta", "7", "7", "tb"]);
    expect(new Set(ids(next)).size).toBe(4);
    expect(next[1]?.played).toBe(false);
  });

  it("adds no more than fit under the limit", () => {
    const nearly = Array.from({ length: QUEUE_LIMIT - 1 }, (_, i) => entry(String(i)));
    expect(queueRows(nearly, [row("7"), row("8")], 0)).toHaveLength(QUEUE_LIMIT);
    expect(queueRows(nearly, [row("7"), row("8")], 0)[0]?.row.id).toBe("7");
  });

  it("clamps a drop point past either end", () => {
    expect(queueRows([entry("a")], [row("7")], 9).map((e) => e.row.id)).toEqual(["ta", "7"]);
    expect(queueRows([entry("a")], [row("7")], -1).map((e) => e.row.id)).toEqual(["7", "ta"]);
  });
});

describe("Keep this flow going", () => {
  it("wants tracks while fewer than five are unplayed", () => {
    const five = ["a", "b", "c", "d", "e"].map((id) => entry(id));
    expect(flowWanted([entry("x", true), ...five])).toBe(false);
    expect(flowWanted(markPlayed(five, ["a"]))).toBe(true);
    expect(flowWanted([])).toBe(true);
  });

  it("goes on from the last six tracks, played or not", () => {
    const list = ["a", "b", "c", "d", "e", "f", "g"].map((id, at) => entry(id, at < 4));
    expect(flowSeeds(list)).toEqual(["tb", "tc", "td", "te", "tf", "tg"]);
    expect(flowSeeds(list.slice(0, 2))).toEqual(["ta", "tb"]);
  });

  it("wants nothing in a full queue, which would only be asked again and again", () => {
    expect(flowWanted(Array.from({ length: QUEUE_LIMIT }, (_, i) => entry(String(i), true)))).toBe(false);
  });

  it("adds what was found only behind the track it follows in key", () => {
    const list = [entry("a"), entry("b")];
    expect(addFlow(list, [row("7"), row("8")], "tb").map((e) => e.row.id)).toEqual(["ta", "tb", "7", "8"]);
    expect(addFlow([], [row("7")], undefined).map((e) => e.row.id)).toEqual(["7"]);
    // Another last track, or one of them queued by hand: a new list, unchanged.
    for (const after of [addFlow(list, [row("7")], "ta"), addFlow(list, [row("ta"), row("8")], "tb")]) {
      expect(after).toEqual(list);
      expect(after).not.toBe(list);
    }
  });
});

describe("played marks", () => {
  it("marks and unmarks only the entries named", () => {
    const marked = markPlayed([entry("a"), entry("b")], ["b"]);
    expect(marked.map((e) => e.played)).toEqual([false, true]);
    expect(markPlayed(marked, ["b"], false).map((e) => e.played)).toEqual([false, false]);
  });

  it("clears every mark at once", () => {
    expect(clearPlayed([entry("a", true), entry("b", true)]).every((e) => !e.played)).toBe(true);
  });
});

describe("moveEntries", () => {
  const list = [entry("a"), entry("b"), entry("c"), entry("d")];

  it("moves entries down into the gap they were dropped on", () => {
    expect(ids(moveEntries(list, new Set(["a"]), 3))).toEqual(["b", "c", "a", "d"]);
    expect(ids(moveEntries(list, new Set(["a"]), 4))).toEqual(["b", "c", "d", "a"]);
  });

  it("moves entries up, keeping their own order", () => {
    expect(ids(moveEntries(list, new Set(["d", "b"]), 0))).toEqual(["b", "d", "a", "c"]);
  });

  it("leaves the order alone for a drop onto the entry's own place", () => {
    expect(ids(moveEntries(list, new Set(["b"]), 1))).toEqual(["a", "b", "c", "d"]);
    expect(ids(moveEntries(list, new Set(["b"]), 2))).toEqual(["a", "b", "c", "d"]);
  });
});

describe("shuffleUnplayed", () => {
  it("draws the unplayed entries in a random order and leaves played ones in place", () => {
    const list = [entry("a", true), entry("b"), entry("c"), entry("d", true), entry("e")];
    // Always the last of what is left: b, c, e comes out reversed.
    expect(ids(shuffleUnplayed(list, () => 0.999))).toEqual(["a", "e", "c", "d", "b"]);
    expect(ids(shuffleUnplayed(list, () => 0))).toEqual(["a", "b", "c", "d", "e"]);
  });

  it("neither loses nor repeats an entry", () => {
    const list = Array.from({ length: 50 }, (_, i) => entry(String(i), i % 7 === 0));
    expect(ids(shuffleUnplayed(list)).sort()).toEqual(ids(list).sort());
  });
});

describe("sortUnplayed", () => {
  it("sorts the unplayed entries over their own places, unknown tracks last", () => {
    const list = [entry("a"), entry("b", true), entry("c"), { ...entry("d"), row: row("ta") }, entry("e")];
    expect(ids(sortUnplayed(list, ["te", "ta", "tb"]))).toEqual(["e", "b", "a", "d", "c"]);
  });
});

describe("followsOrder", () => {
  it("holds while the unplayed entries keep their order, whatever is played or taken out", () => {
    const list = [entry("a"), entry("b"), entry("c")];
    const order = ["a", "b", "c"];
    expect(followsOrder(list, order)).toBe(true);
    expect(followsOrder(markPlayed(list, ["b"]), order)).toBe(true);
    expect(followsOrder(removeEntries(list, new Set(["a"])), order)).toBe(true);
    expect(followsOrder(moveEntries(list, new Set(["a"]), 3), order)).toBe(false);
    expect(followsOrder([...list, entry("d")], order)).toBe(false);
  });
});

describe("applyQueueOp", () => {
  it("does what the panel asks for", () => {
    const list = [entry("a"), entry("b", true), entry("c")];
    expect(ids(applyQueueOp(list, { kind: "remove", ids: ["b"] }))).toEqual(["a", "c"]);
    expect(applyQueueOp(list, { kind: "unplayed", ids: ["b"] }).some((e) => e.played)).toBe(false);
    expect(ids(applyQueueOp(list, { kind: "move", ids: ["a"], at: 3 }))).toEqual(["b", "c", "a"]);
    expect(applyQueueOp(list, { kind: "clearPlayed" }).some((e) => e.played)).toBe(false);
    expect(ids(applyQueueOp(list, { kind: "shuffle" })).sort()).toEqual(["a", "b", "c"]);
  });
});

describe("removeEntries", () => {
  it("takes out only the entries named, not other copies of the same track", () => {
    const list = [entry("a"), { ...entry("b"), row: row("ta") }, entry("c")];
    expect(ids(removeEntries(list, new Set(["a"])))).toEqual(["b", "c"]);
  });
});

describe("withoutTracks", () => {
  const list = [entry("a"), entry("b", true), { ...entry("c"), row: row("tb") }, entry("d", true), entry("e")];

  it("takes out every copy and goes on below the track that played", () => {
    const { left, next } = withoutTracks(list, new Set(["tb"]), "tb");
    expect(ids(left)).toEqual(["a", "d", "e"]);
    expect(next?.id).toBe("e");
  });

  it("goes on below the copy that plays, not below one still to come", () => {
    const twice = [entry("a", true), entry("b"), { ...entry("c"), row: row("ta") }, entry("d")];
    expect(withoutTracks(twice, new Set(["ta"]), "ta").next?.id).toBe("b");
  });

  it("goes on from the top with nothing unplayed below, or with a track that is not in the queue", () => {
    expect(withoutTracks(list, new Set(["te"]), "te").next?.id).toBe("a");
    expect(withoutTracks(list, new Set(["tx"]), "tx").next?.id).toBe("a");
    expect(withoutTracks([entry("a")], new Set(["ta"]), "ta")).toEqual({ left: [], next: null });
  });
});

describe("sanitiseQueue", () => {
  it("keeps what it wrote itself", () => {
    const list = [entry("a", true), entry("b")];
    const written = JSON.stringify(list);
    expect(sanitiseQueue(JSON.parse(written))).toEqual(list);
  });

  it("drops entries that could not be listed or loaded, and repeated entry ids", () => {
    const restored = sanitiseQueue([
      entry("a"), entry("a"), null, "x", { id: "b" }, { id: "c", row: { id: 5, title: "", artist: "" } },
      { id: "d", row: { id: "1", title: {}, artist: "" } }, { id: "e", row: { id: "1", title: "T", artist: "A" }, played: "yes" },
    ]);
    expect(ids(restored)).toEqual(["a", "e"]);
    expect(restored[1]?.played).toBe(false);
    expect(sanitiseQueue("nope")).toEqual([]);
  });

  it("drops the date labels of an earlier locale and stops at the limit", () => {
    const labelled = { id: "a", row: { ...row("1"), dateLabels: { dateAdded: "old" } }, played: false };
    expect(sanitiseQueue([labelled])[0]?.row.dateLabels).toBeUndefined();
    const many = Array.from({ length: QUEUE_LIMIT + 5 }, (_, i) => entry(String(i)));
    expect(sanitiseQueue(many)).toHaveLength(QUEUE_LIMIT);
  });
});
