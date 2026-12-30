import { describe, expect, it } from "vitest";

import type { RowDto, TempoPoint } from "@/ipc/types";
import {
  chooseAutomix, entryMsOf, kickEndMs, lowsOf, mixStartBeat, planMix, tempoAt,
  type AutomixState, type Mix, type MixDeck, type OutgoingDeck,
} from "./automix";
import { NO_BEATS, type BeatGrid } from "./player";
import type { QueueEntry } from "./playQueue";

/** `count` beats at `timeOf(n)`, in whole milliseconds as a grid keeps them, with beat `downbeat` the first 1. */
function gridOf(count: number, timeOf: (n: number) => number, downbeat = 0): BeatGrid {
  const beats = Array.from({ length: count }, (_, n) => n);
  return {
    times: Uint32Array.from(beats, (n) => Math.round(timeOf(n))),
    numbers: Uint8Array.from(beats, (n) => ((n - downbeat + 4) % 4) + 1),
    tempos: new Uint16Array(count),
  };
}

/** A track of `count` beats of `beatMs` that ends on its last beat's end. */
function track(bpm: number, count: number, beatMs: number, more: Partial<OutgoingDeck> = {}): OutgoingDeck {
  return {
    loadId: 1, grid: gridOf(count, (n) => n * beatMs), bpmX100: bpm * 100, durationMs: count * beatMs,
    positionMs: 0, curve: [{ ms: 0, tempo: 1 }], ...more,
  };
}

const next = (bpm: number, count: number, beatMs: number, more: Partial<MixDeck> = {}): MixDeck =>
  ({ ...track(bpm, count, beatMs), loadId: 2, ...more });

const mixOf = (out: OutgoingDeck, into: MixDeck, doubleHalf = true): Mix => planMix("a", out, into, doubleHalf);

/** The real time a deck on `curve` takes from one place in its track to another, by adding up small steps. */
function travel(curve: readonly TempoPoint[], fromMs: number, toMs: number, steps = 200): number {
  const step = (toMs - fromMs) / steps;
  let time = 0;
  for (let n = 0; n < steps; n++) time += step / tempoAt(curve, fromMs + (n + 0.5) * step);
  return time;
}

/**
 * The most the two decks are apart in real time on any of the 32 beats.
 * `outBeats` and `inBeats` are where the beats of each track are, the first
 * one the start of the mix; `factor` beats of the new track go in one of the
 * old one. Beats between two known ones lie on the line between them.
 */
function apart(mix: Mix, outBeats: readonly number[], inBeats: readonly number[], factor: number): number {
  const inAt = (beat: number) => {
    const before = Math.min(Math.floor(beat), inBeats.length - 2);
    const from = inBeats[before]!;
    return from + (beat - before) * (inBeats[before + 1]! - from);
  };
  let outTime = 0;
  let inTime = 0;
  let most = 0;
  for (let n = 1; n <= 32; n++) {
    outTime += travel(mix.fromCurve, outBeats[n - 1]!, outBeats[n]!);
    // In halves, so no half holds a beat of the new track inside it.
    inTime += travel(mix.toCurve, inAt((n - 1) * factor), inAt((n - 0.5) * factor));
    inTime += travel(mix.toCurve, inAt((n - 0.5) * factor), inAt(n * factor));
    most = Math.max(most, Math.abs(outTime - inTime));
  }
  return most;
}

const beatsFrom = (firstMs: number, beatMs: number, count: number) =>
  Array.from({ length: count + 1 }, (_, n) => firstMs + n * beatMs);

describe("tempoAt", () => {
  it("draws a line between points, holds the ends and steps where two points meet", () => {
    const curve = [{ ms: 100, tempo: 1 }, { ms: 200, tempo: 1.1 }, { ms: 200, tempo: 0.9 }, { ms: 300, tempo: 1 }];
    expect(tempoAt(curve, 0)).toBe(1);
    expect(tempoAt(curve, 150)).toBeCloseTo(1.05, 12);
    expect(tempoAt(curve, 199.999)).toBeCloseTo(1.1, 5);
    expect(tempoAt(curve, 200)).toBe(0.9);
    expect(tempoAt(curve, 250)).toBeCloseTo(0.95, 12);
    expect(tempoAt(curve, 900)).toBe(1);
  });
});

describe("where the mix starts", () => {
  it("is 32 beats before the end of a track that ends on a bar", () => {
    expect(mixStartBeat(gridOf(200, (n) => n * 500), 100_000)).toBe(168);
  });

  it("is the last bar line with 32 beats after it when the track does not end on one", () => {
    // 202 beats: beat 170 has 32 left but is the third of its bar.
    expect(mixStartBeat(gridOf(202, (n) => n * 500), 101_000)).toBe(168);
  });

  it("allows the last beat to be cut off by half a beat and no more", () => {
    const grid = gridOf(200, (n) => n * 500);
    expect(mixStartBeat(grid, 99_800)).toBe(168);
    expect(mixStartBeat(grid, 99_700)).toBe(164);
  });

  it("trusts the grid when the length is not known, and finds none in a short or empty one", () => {
    expect(mixStartBeat(gridOf(200, (n) => n * 500), 0)).toBe(168);
    expect(mixStartBeat(gridOf(32, (n) => n * 500), 16_000)).toBe(0);
    expect(mixStartBeat(gridOf(31, (n) => n * 500), 15_500)).toBe(-1);
    expect(mixStartBeat(NO_BEATS, 100_000)).toBe(-1);
  });
});

describe("the last 32 beats with a kick", () => {
  /**
   * The low end of 200 beats of 500 ms, 150 columns a second: a low hum, and
   * a kick at full height on each beat that `kicked` names.
   */
  const lowEnd = (kicked: (beat: number) => boolean, hum = 8): Uint8Array => {
    const lows = new Uint8Array(15_000).fill(hum);
    for (let beat = 0; beat < 200; beat++) {
      if (kicked(beat)) lows.fill(120, beat * 75, beat * 75 + 6);
    }
    return lows;
  };
  const grid = gridOf(200, (n) => n * 500);
  const into = next(125, 200, 480);

  it("finds the bar line after the last bar with a kick", () => {
    expect(kickEndMs(lowEnd((beat) => beat < 160), grid)).toBe(80_000);
    // The same bar with its last kick left out for a fill.
    expect(kickEndMs(lowEnd((beat) => beat < 159), grid)).toBe(80_000);
    // One more hit on the bar line, as a track ends, is not a bar with a kick.
    expect(kickEndMs(lowEnd((beat) => beat <= 160), grid)).toBe(80_000);
    // A kick that comes back counts: it is the last one that matters.
    expect(kickEndMs(lowEnd((beat) => beat < 100 || (beat >= 120 && beat < 180)), grid)).toBe(90_000);
  });

  it("finds none when the kick lasts to the end, or there is nothing to find it in", () => {
    expect(kickEndMs(lowEnd(() => true), grid)).toBeNull();
    expect(kickEndMs(lowEnd(() => false, 0), grid)).toBeNull();
    expect(kickEndMs(new Uint8Array(), grid)).toBeNull();
    expect(kickEndMs(lowEnd((beat) => beat < 160), NO_BEATS)).toBeNull();
  });

  it("reads the low end from three bands, and from a colour detail without them", () => {
    // Low, mid, high.
    expect(Array.from(lowsOf(Uint8Array.of(90, 1, 2, 0, 3, 4, 127, 5, 6), "bandsDetail"))).toEqual([90, 0, 127]);
    // rrrgggbbbhhhhh00: red 7 at height 31, red 2 at height 10, green alone, red without height.
    const words = [0b111_000_000_11111_00, 0b010_111_111_01010_00, 0b000_111_000_11111_00, 0b111_000_000_00000_00];
    const colour = Uint8Array.from(words.flatMap((word) => [word >> 8, word & 0xff]));
    expect(Array.from(lowsOf(colour, "colourDetail"))).toEqual([217, 20, 0, 0]);
    expect(lowsOf(new Uint8Array(), "colourDetail")).toHaveLength(0);
  });

  it("counts the bars as the grid does", () => {
    // The third beat is the first 1: bar lines are on 2 + 4n.
    expect(kickEndMs(lowEnd((beat) => beat < 160), gridOf(200, (n) => n * 500, 2))).toBe(81_000);
  });

  it("mixes there, on the beat, and leaves what comes after unheard", () => {
    const mix = mixOf(track(120, 200, 500, { lows: lowEnd((beat) => beat < 160) }), into);
    expect(mix.startMs).toBeCloseTo(64_000, 6);
    expect(mix.fadeMs).toBeCloseTo(15_360, 6);
    expect(apart(mix, beatsFrom(64_000, 500, 32), beatsFrom(0, 480, 64), 1)).toBeLessThan(0.001);
  });

  it("mixes in the track's last 32 beats when the kick lasts to the end", () => {
    expect(mixOf(track(120, 200, 500, { lows: lowEnd(() => true) }), into).startMs).toBeCloseTo(84_000, 6);
  });

  it("mixes in the track's last 32 beats when the playhead is past those with a kick", () => {
    const out = track(120, 200, 500, { lows: lowEnd((beat) => beat < 160), positionMs: 64_001 });
    expect(mixOf(out, into).startMs).toBeCloseTo(84_000, 6);
  });

  it("does so when the kick stops before there are 32 beats of it", () => {
    expect(mixOf(track(120, 200, 500, { lows: lowEnd((beat) => beat < 24) }), into).startMs).toBeCloseTo(84_000, 6);
  });
});

describe("a grid that stops before the track does", () => {
  // The track is 200 beats long and the grid has the first 150.
  const short = (timeOf: (n: number) => number, durationMs: number) =>
    track(120, 150, 500, { grid: gridOf(150, timeOf), durationMs });

  it("goes on at its last beat length, so the mix is still in the last 32 beats", () => {
    const mix = mixOf(short((n) => n * 500, 100_000), next(125, 200, 480));
    expect(mix.startMs).toBeCloseTo(84_000, 6);
    expect(apart(mix, beatsFrom(84_000, 500, 32), beatsFrom(0, 480, 64), 1)).toBeLessThan(0.001);
  });

  it("goes on with the bar count, and starts on a bar line", () => {
    // The third beat is the first 1.
    const grid = gridOf(150, (n) => n * 500, 2);
    const mix = mixOf(track(120, 150, 500, { grid, durationMs: 102_300 }), next(120, 200, 500));
    // Bar lines are on 2 + 4n. The 32 beats from 170 end at 101 s, those from 174 past the track's end.
    expect(mix.startMs).toBeCloseTo(85_000, 6);
  });

  it("stays as it is when its last beats are uneven", () => {
    const uneven = (n: number) => n * 500 + (n % 2) * 20;
    // 150 beats: 116 is the last 1 with 32 after it inside the grid.
    expect(mixOf(short(uneven, 100_000), next(120, 200, 500)).startMs).toBe(58_000);
  });
});

describe("a mix on the beat", () => {
  // Beats of whole milliseconds, so what the two curves should do is exact.
  const cases = [
    { name: "equal BPM", out: [120, 500], into: [120, 500], factor: 1, start: 84_000, fade: 16_000, first: 1, half: 1 },
    { name: "a faster track", out: [120, 500], into: [125, 480], factor: 1, start: 84_000, fade: 15_360, first: 0.96, half: 0.98 },
    { name: "a slower track", out: [125, 480], into: [120, 500], factor: 1, start: 80_640, fade: 16_000, first: 1.0416666667, half: 1.0208333333 },
    { name: "a track at double the BPM", out: [75, 800], into: [150, 400], factor: 2, start: 134_400, fade: 25_600, first: 1, half: 1 },
    { name: "a track at half the BPM", out: [150, 400], into: [75, 800], factor: 0.5, start: 67_200, fade: 12_800, first: 1, half: 1 },
  ] as const;

  it.each(cases)("keeps the decks on the same beat for all 32 beats: $name", ({ out, into, factor, start, fade, first, half }) => {
    // The new track's first downbeat is its third beat, 250 ms in plus two beats.
    const entry = 250 + 2 * into[1];
    const mix = mixOf(
      track(out[0], 200, out[1]),
      next(into[0], 200, into[1], { grid: gridOf(200, (n) => 250 + n * into[1], 2) }),
    );
    expect(mix).toMatchObject({ from: "a", fromLoadId: 1, toLoadId: 2 });
    expect(mix.startMs).toBeCloseTo(start, 6);
    expect(mix.entryMs).toBeCloseTo(entry, 6);
    expect(mix.fadeMs).toBeCloseTo(fade, 6);
    expect(apart(mix, beatsFrom(start, out[1], 32), beatsFrom(entry, into[1], 64 * factor), factor)).toBeLessThan(0.001);

    // The new track starts at the old one's BPM, is halfway at 32 beats and at its own speed at 64.
    expect(tempoAt(mix.toCurve, entry)).toBeCloseTo(first, 9);
    expect(tempoAt(mix.toCurve, entry + fade)).toBeCloseTo(half, 9);
    expect(mix.toCurve.at(-1)?.ms).toBeCloseTo(entry + 2 * fade, 6);
    expect(mix.toCurve.at(-1)?.tempo).toBe(1);
  });

  it("takes both decks to the BPM halfway by the end of the 32 beats, from the outgoing deck's own", () => {
    const mix = mixOf(track(120, 200, 500), next(125, 200, 480));
    expect(tempoAt(mix.fromCurve, 0)).toBe(1);
    expect(tempoAt(mix.fromCurve, 83_999)).toBeCloseTo(1, 9);
    // 122.5 BPM on both: 122.5 / 120 and 122.5 / 125.
    expect(tempoAt(mix.fromCurve, 100_000)).toBeCloseTo(122.5 / 120, 9);
    expect(tempoAt(mix.toCurve, 15_360)).toBeCloseTo(122.5 / 125, 9);
  });

  it("starts from the BPM the outgoing deck plays at, not the one of its file", () => {
    // 120 BPM played 5 % faster is 126.
    const mix = mixOf(track(120, 200, 500, { curve: [{ ms: 0, tempo: 1.05 }] }), next(120, 200, 500));
    expect(tempoAt(mix.fromCurve, 84_000)).toBeCloseTo(1.05, 9);
    expect(tempoAt(mix.toCurve, 0)).toBeCloseTo(1.05, 9);
    expect(apart(mix, beatsFrom(84_000, 500, 32), beatsFrom(0, 500, 64), 1)).toBeLessThan(0.001);
  });

  it("reads a line through beats that were rounded to whole milliseconds", () => {
    // 128 and 126 BPM: 468.75 ms and 476.19 ms a beat, neither a whole number.
    const outBeat = 60_000 / 128;
    const inBeat = 60_000 / 126;
    const mix = mixOf(
      track(128, 400, 1, { grid: gridOf(400, (n) => 123.4 + n * outBeat), durationMs: 123.4 + 400 * outBeat }),
      next(126, 400, 1, { grid: gridOf(400, (n) => 87.7 + n * inBeat), durationMs: 0 }),
    );
    // No shiver: the tempo never moves more than one beat's share of the ramp.
    const steps = mix.fromCurve.map((point, n) => Math.abs(point.tempo - (mix.fromCurve[n - 1] ?? point).tempo));
    expect(Math.max(...steps)).toBeLessThan(0.0003);
    // Against where the beats really are, before the rounding.
    for (let n = 0; n <= 32; n++) {
      const out = travel(mix.fromCurve, mix.startMs!, 123.4 + (368 + n) * outBeat, 200 * Math.max(n, 1));
      const into = travel(mix.toCurve, mix.entryMs, 87.7 + n * inBeat, 200 * Math.max(n, 1));
      expect(Math.abs(out - into)).toBeLessThan(0.5);
    }
  });

  describe("with a track played by hand, its beats of different lengths", () => {
    const lengths = [480, 500, 520, 510, 490];
    const byHand = (n: number) =>
      40 + Math.floor(n / 5) * 2500 + lengths.slice(0, n % 5).reduce((sum, length) => sum + length, 0);
    const grid = gridOf(201, byHand);
    const live = { grid, bpmX100: 12_000, durationMs: byHand(200) };

    it("keeps the beats together going out", () => {
      const mix = mixOf(track(120, 201, 500, live), next(125, 201, 480));
      expect(mix.startMs).toBe(84_040);
      const out = Array.from(grid.times.subarray(168, 201));
      expect(apart(mix, out, beatsFrom(0, 480, 64), 1)).toBeLessThan(0.001);
      // Beat 168 lasts 510 ms where the average is 500: a step to 1.02.
      expect(tempoAt(mix.fromCurve, 84_039.99)).toBeCloseTo(1, 6);
      expect(tempoAt(mix.fromCurve, 84_040)).toBeCloseTo(1.02, 9);
    });

    it("keeps the beats together coming in, and ends at its own speed", () => {
      const mix = mixOf(track(125, 200, 480), next(120, 201, 500, live));
      expect(mix.entryMs).toBe(40);
      expect(apart(mix, beatsFrom(80_640, 480, 32), Array.from(grid.times.subarray(0, 65)), 1)).toBeLessThan(0.001);
      expect(mix.toCurve.at(-1)).toEqual({ ms: byHand(64), tempo: 1 });
    });
  });

  it("goes on from the outgoing deck's own ramp when that has not ended", () => {
    // 60 beats of 480 ms, still on the ramp that brought it in: 0.96 at its
    // start and 1 at 30.72 s. The mix starts at beat 28, 13.44 s.
    const ramp = [{ ms: 0, tempo: 0.96 }, { ms: 30_720, tempo: 1 }];
    const mix = mixOf(track(125, 60, 480, { curve: ramp }), next(120, 200, 500));
    expect(mix.startMs).toBeCloseTo(13_440, 6);
    expect(tempoAt(mix.fromCurve, 6_720)).toBeCloseTo(0.96875, 9);
    expect(tempoAt(mix.fromCurve, 13_440)).toBeCloseTo(0.9775, 9);
    // The new track comes in at the BPM of that moment: 0.9775 x 125 = 122.1875.
    expect(tempoAt(mix.toCurve, 0)).toBeCloseTo(122.1875 / 120, 9);
    expect(apart(mix, beatsFrom(13_440, 480, 32), beatsFrom(0, 500, 64), 1)).toBeLessThan(0.001);
  });
});

describe("one after the other, when they cannot be on the beat", () => {
  const plain = { startMs: null, fadeMs: 0, fromCurve: [] };
  const good = track(120, 200, 500);

  it.each<[string, OutgoingDeck]>([
    ["the outgoing track has no grid", { ...good, grid: NO_BEATS }],
    ["the outgoing track has no BPM", { ...good, bpmX100: 0 }],
    ["it has fewer than 32 beats", track(120, 31, 500)],
    ["the playhead is past the start of the mix", { ...good, positionMs: 84_001 }],
  ])("plays the outgoing track out when %s", (_, out) => {
    const into = next(120, 200, 500, { grid: gridOf(200, (n) => 100 + n * 500, 1) });
    // The first downbeat is the second beat.
    expect(mixOf(out, into)).toMatchObject({ ...plain, entryMs: 600, toCurve: [{ ms: 600, tempo: 1 }] });
  });

  it("starts a new track without a grid at its beginning", () => {
    expect(mixOf(good, next(120, 0, 500, { grid: NO_BEATS, durationMs: 60_000 })))
      .toMatchObject({ ...plain, entryMs: 0, toCurve: [{ ms: 0, tempo: 1 }] });
    expect(entryMsOf(NO_BEATS)).toBe(0);
  });

  it("does so when the tempo would be more than a deck can do", () => {
    // 70 next to 150 matches at half, but not with double and half off.
    const out = track(70, 200, 60_000 / 70);
    const into = next(150, 200, 400);
    expect(mixOf(out, into, true).startMs).not.toBeNull();
    expect(mixOf(out, into, false)).toMatchObject(plain);
  });

  it("does so when the new track is over before the 32 beats are", () => {
    expect(mixOf(good, next(120, 20, 500))).toMatchObject(plain);
  });
});

describe("chooseAutomix", () => {
  const entry = (id: string, played = false): QueueEntry =>
    ({ id, row: { id: `t${id}`, title: id, artist: "" } as RowDto, played });
  const state = (over: Partial<AutomixState> = {}): AutomixState => ({
    playing: { a: true, b: false }, mixing: false, handover: null,
    loads: { a: "1:x", b: null }, spent: { a: "1:x", b: null }, cued: null,
    queue: [entry("1", true), entry("2"), entry("3")], ...over,
  });

  it("loads the first unplayed entry on the deck that is silent, whichever that is", () => {
    expect(chooseAutomix(state())).toEqual({ kind: "load", deck: "b", entry: entry("2") });
    expect(chooseAutomix(state({ playing: { a: false, b: true }, loads: { a: "1:x", b: "1:y" } })))
      .toEqual({ kind: "load", deck: "a", entry: entry("2") });
  });

  it("waits while no deck plays, both do, or a mix runs", () => {
    expect(chooseAutomix(state({ playing: { a: false, b: false } }))).toEqual({ kind: "wait" });
    expect(chooseAutomix(state({ playing: { a: true, b: true } }))).toEqual({ kind: "wait" });
    expect(chooseAutomix(state({ mixing: true }))).toEqual({ kind: "wait" });
  });

  it("goes on from a deck whose track is over", () => {
    expect(chooseAutomix(state({ playing: { a: false, b: false }, handover: "a" }))).toMatchObject({ kind: "load", deck: "b" });
  });

  it("mixes in the entry it loaded while that is the first of the queue, and loads the other one when it is not", () => {
    const cued = { deck: "b" as const, load: "1:t2", entryId: "2", byHand: false };
    const loaded = state({ loads: { a: "1:x", b: "1:t2" }, cued });
    expect(chooseAutomix(loaded)).toEqual({ kind: "mix", from: "a" });
    expect(chooseAutomix({ ...loaded, queue: [entry("3"), entry("2")] })).toEqual({ kind: "load", deck: "b", entry: entry("3") });
    // Taken out of the queue, with nothing after it.
    expect(chooseAutomix({ ...loaded, queue: [entry("1", true)] })).toEqual({ kind: "wait" });
  });

  it("mixes in an entry dropped on the deck, whatever is first in the queue", () => {
    const cued = { deck: "b" as const, load: "1:t3", entryId: "3", byHand: true };
    expect(chooseAutomix(state({ loads: { a: "1:x", b: "1:t3" }, cued }))).toEqual({ kind: "mix", from: "a" });
  });

  it("mixes in a track loaded by hand, also with an empty queue", () => {
    expect(chooseAutomix(state({ loads: { a: "1:x", b: "4:hand" } }))).toEqual({ kind: "mix", from: "a" });
    expect(chooseAutomix(state({ loads: { a: "1:x", b: "4:hand" }, queue: [] }))).toEqual({ kind: "mix", from: "a" });
  });

  it("replaces a track that has played, or was there before AUTOMIX went on", () => {
    expect(chooseAutomix(state({ loads: { a: "1:x", b: "3:old" }, spent: { a: "1:x", b: "3:old" } })))
      .toMatchObject({ kind: "load", deck: "b" });
  });

  it("lets the track play to its end with an empty queue", () => {
    expect(chooseAutomix(state({ queue: [] }))).toEqual({ kind: "wait" });
  });
});
