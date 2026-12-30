/**
 * AutoMix: the next track of the queue, mixed into the last beats of the one
 * that plays that still have a kick. How many is the mix length `L`: 32, 64,
 * 96 or 128 beats, from Preferences › AutoMix.
 *
 * Nothing here is timed. A deck gets its tempo as a function of its own track
 * position (a tempo curve), so two decks whose curves follow the same BPM, and
 * that start on the same beat, stay on the same beat whatever the commands
 * did on their way: see `automix_arm` in `crates/rbl-deck`.
 *
 * With `n` counting the outgoing track's beats from the start of the mix, both
 * decks follow BPM(n) = B0 + (B1 - B0) * n / 2L. B0 is what the outgoing track
 * plays at when the mix starts and B1 is the incoming track's own BPM. The
 * outgoing deck stops at n = L, halfway between the two, and the incoming one
 * goes on to n = 2L, where it plays at its own speed.
 *
 * With the low swap on, a plan also says where the low band goes over to the
 * incoming track, some beats into the mix. The engine does that with the low
 * kill of each channel.
 *
 * Pure functions only, so the arithmetic is testable without a deck. The
 * controller that sends the plans is `useAutomix`.
 */
import type { AutomixPlan, DeckId, TempoPoint, WaveformKind } from "@/ipc/types";
import { DETAIL_WAVE_COLUMNS_PER_SECOND, NO_BEATS, type BeatGrid } from "./player";
import { nextUnplayed, type QueueEntry } from "./playQueue";
import { MAX_TEMPO, MIN_TEMPO, tempoFor } from "./sync";

/**
 * How far a beat may be off a straight line for the line to be used, in ms.
 * A grid stores whole milliseconds, so the beats of a constant tempo sit up
 * to half a millisecond off it, and a hand-corrected grid a little more.
 */
const STRAIGHT_MS = 2.5;

export function otherDeck(deck: DeckId): DeckId {
  return deck === "a" ? "b" : "a";
}

/** Where a track is mixed in: its first downbeat, or its start without a grid. */
export function entryMsOf(grid: BeatGrid): number {
  return grid.times[grid.numbers.indexOf(1)] ?? 0;
}

/** A curve's tempo at a place in the track, read as the engine reads it. */
export function tempoAt(curve: readonly TempoPoint[], ms: number): number {
  let before: TempoPoint | null = null;
  for (const point of curve) {
    if (point.ms > ms) {
      if (before === null) return point.tempo;
      return before.tempo + ((point.tempo - before.tempo) * (ms - before.ms)) / (point.ms - before.ms);
    }
    before = point;
  }
  return before?.tempo ?? 1;
}

/** The least-squares line through evenly counted beats, or null when one is off it. */
function straightLine(times: readonly number[]): { start: number; length: number } | null {
  if (times.length < 2) return null;
  const middle = (times.length - 1) / 2;
  const mean = times.reduce((sum, time) => sum + time, 0) / times.length;
  let above = 0;
  let below = 0;
  times.forEach((time, n) => {
    above += (n - middle) * (time - mean);
    below += (n - middle) ** 2;
  });
  const length = above / below;
  const start = mean - length * middle;
  return times.every((time, n) => Math.abs(time - (start + n * length)) <= STRAIGHT_MS) ? { start, length } : null;
}

/**
 * Where beat `first` and the `count` beats after it fall, in ms: `count + 1`
 * places. On a line where the grid is one, or a grid's whole milliseconds
 * would be heard as a tempo that shivers. Past the grid's end the beats go on
 * at the length they had.
 */
function beatTimes(grid: Beats, first: number, count: number): number[] {
  const times = Array.from(grid.times.subarray(first, first + count + 1));
  const line = straightLine(times);
  if (line) return Array.from({ length: count + 1 }, (_, n) => line.start + n * line.length);
  while (times.length <= count) {
    const last = times.at(-1) ?? 0;
    times.push(last + last - (times.at(-2) ?? last));
  }
  return times;
}

/** The tempo that plays each of these beats at `bpmAt` its number. */
function curveOver(beats: readonly number[], bpmAt: (beat: number) => number): TempoPoint[] {
  const curve: TempoPoint[] = [];
  const add = (ms: number, tempo: number) => {
    const last = curve.at(-1);
    // Beats of one length join up; a change of length is a step on the beat.
    if (last?.ms !== ms || Math.abs(last.tempo - tempo) > 1e-9) curve.push({ ms, tempo });
  };
  for (let n = 1; n < beats.length; n++) {
    const from = beats[n - 1] ?? 0;
    const to = beats[n] ?? 0;
    const minutes = (to - from) / 60_000;
    add(from, bpmAt(n - 1) * minutes);
    add(to, bpmAt(n) * minutes);
  }
  return curve;
}

/** The shortest beat a grid is continued with, in ms. Anything under it is no tempo. */
const SHORTEST_BEAT_MS = 100;

/**
 * How many of a grid's last beats have to be on a line for it to be carried
 * on. Not the mix length: where the next beat falls has nothing to do with
 * how long the mix is, and the kick is found in the same grid at any length.
 */
const TAIL_BEATS = 32;

/** The part of a grid that says where the beats are. */
type Beats = Pick<BeatGrid, "times" | "numbers">;

/**
 * A grid that stops before the track does, carried on to the track's end with
 * its last beat length and its bar count, as `extend_to` in
 * `crates/rbl-analysis` does. Only when its last `TAIL_BEATS` beats are on a
 * line: where the next beat of an uneven tail falls is anyone's guess.
 */
function toTheEnd(grid: BeatGrid, durationMs: number): Beats {
  const { times, numbers } = grid;
  const line = times.length > TAIL_BEATS ? straightLine(Array.from(times.subarray(-TAIL_BEATS - 1))) : null;
  if (line === null || line.length < SHORTEST_BEAT_MS) return grid;
  const missing = Math.ceil((durationMs - line.start) / line.length) - 1 - TAIL_BEATS;
  if (missing <= 0) return grid;
  const last = numbers.at(-1) ?? 1;
  return {
    times: Uint32Array.from({ length: times.length + missing }, (_, n) =>
      times[n] ?? Math.round(line.start + (n - times.length + 1 + TAIL_BEATS) * line.length)),
    numbers: Uint8Array.from({ length: times.length + missing }, (_, n) =>
      numbers[n] ?? ((last + n - times.length) % 4) + 1),
  };
}

/** A beat has a kick when its low end reaches this share of the track's loud level, */
const KICK_SHARE = 0.5;
/** which is the level this share of its beats stay under. */
const LOUD_BEATS = 0.9;
/** A bar has a kick when this many of its beats do: one last hit on a bar line is no bar. */
const KICK_BEATS = 2;

/**
 * How much low end each column of a detail waveform has, 150 columns a second:
 * the low band of the three-band detail (`PWV7`, three bytes a column: low,
 * mid, high), or the height times the red of the colour detail (`PWV5`, two
 * bytes: `rrrgggbbbhhhhh00`), whose red runs with the low band. A track that
 * rekordbox analysed before it had three bands has the colour detail alone.
 */
export function lowsOf(detail: Uint8Array, kind: Extract<WaveformKind, "bandsDetail" | "colourDetail">): Uint8Array {
  if (kind === "bandsDetail") return detail.filter((_, at) => at % 3 === 0);
  return Uint8Array.from({ length: detail.length >> 1 }, (_, at) => {
    const word = ((detail[at * 2] ?? 0) << 8) | (detail[at * 2 + 1] ?? 0);
    return ((word >> 2) & 0x1f) * (word >> 13);
  });
}

/**
 * Where the kick stops, in ms: the bar line that closes the last bar with a
 * kick in it. Null when that bar is the last one there is, so the kick lasts
 * to the end, and when there is no waveform to find it in.
 *
 * `lows` is the low end of each column, from `lowsOf`. The loudest column
 * inside a beat stands for its kick.
 */
// ponytail: a level and nothing else, so a bass note on the beat counts as a
// kick. The beat score of the build-up rule (`crates/rbl-index`) tells the two
// apart, if this is ever heard.
export function kickEndMs(lows: Uint8Array, grid: Beats): number | null {
  const { times, numbers } = grid;
  const column = (ms: number) => Math.round((ms * DETAIL_WAVE_COLUMNS_PER_SECOND) / 1000);
  const beats = Array.from(times, (time, n) => {
    const next = times[n + 1] ?? time + time - (times[n - 1] ?? time);
    return lows.subarray(column(time), column(next)).reduce((most, low) => Math.max(most, low), 0);
  });
  const loud = [...beats].sort((a, b) => a - b)[Math.floor(beats.length * LOUD_BEATS)] ?? 0;
  if (loud === 0) return null;
  let close = times.length;
  for (let at = times.length - 1; at >= 0; at--) {
    if (numbers[at] !== 1) continue;
    const kicks = beats.slice(at, close).filter((low) => low >= loud * KICK_SHARE).length;
    if (kicks >= KICK_BEATS) return times[close] ?? null;
    close = at;
  }
  return null;
}

/**
 * The beat the mix starts on: the latest downbeat with `mixBeats` beats after
 * it before `endMs`, half a beat over allowed. That is the track's end, or
 * where its kick stops; 0 when it is not known. Only the beat that closes the
 * mix may lie past the grid's own end. -1 when there is none.
 */
export function mixStartBeat(grid: Beats, endMs: number, mixBeats: number): number {
  const { times, numbers } = grid;
  const last = times.length - 1;
  const lastTime = times[last] ?? 0;
  const beat = lastTime - (times[last - 1] ?? lastTime);
  const end = endMs > 0 ? endMs : Infinity;
  for (let at = last + 1 - mixBeats; at >= 0; at--) {
    if (numbers[at] === 1 && (times[at + mixBeats] ?? lastTime + beat) <= end + beat / 2) return at;
  }
  return -1;
}

/** A deck as the planner sees it. */
export interface MixDeck {
  loadId: number;
  grid: BeatGrid;
  /** Hundredths of a BPM, the file's own tempo; 0 when it is not known. */
  bpmX100: number;
  /** 0 when it is not known. */
  durationMs: number;
}

export interface OutgoingDeck extends MixDeck {
  positionMs: number;
  /** The tempo it plays at from here to its end: one point for a constant one. */
  curve: readonly TempoPoint[];
  /** Its low end by column, from `lowsOf`, which the kick is found in; without it the mix is at the track's end. */
  lows?: Uint8Array;
}

export type Mix = Omit<AutomixPlan, "id">;

/**
 * The part of a mix that keeps the two on the beat, or null when they cannot
 * be. The outgoing track's `mixBeats` beats are the last ones before `endMs`,
 * and the tempo takes twice as many to reach the new track's own.
 */
function syncedMix(
  out: OutgoingDeck, into: MixDeck, doubleHalf: boolean, endMs: number, mixBeats: number, lowSwapBeats: number | null,
): Pick<Mix, "startMs" | "entryMs" | "fadeMs" | "lowSwapMs" | "fromCurve" | "toCurve"> | null {
  if (out.bpmX100 <= 0 || into.bpmX100 <= 0) return null;
  const beats = toTheEnd(out.grid, out.durationMs);
  const first = mixStartBeat(beats, endMs, mixBeats);
  const entry = into.grid.numbers.indexOf(1);
  if (first < 0 || entry < 0) return null;

  const rampBeats = 2 * mixBeats;
  const leaving = beatTimes(beats, first, mixBeats);
  const startMs = leaving[0] ?? 0;
  if (out.positionMs >= startMs) return null;
  const startTempo = tempoAt(out.curve, startMs);
  const startBpm = (startTempo * mixBeats * 60_000) / ((leaving[mixBeats] ?? 0) - startMs);

  // Beats of the new track per beat of the old one, chosen as BEAT SYNC does.
  const ratio = tempoFor(
    { bpmX100: startBpm * 100, position: 0, grid: NO_BEATS },
    { bpmX100: into.bpmX100, position: 0, grid: NO_BEATS },
    { doubleHalf },
  );
  const factor = [1, 2, 0.5].find((f) => Math.abs((ratio * into.bpmX100) / (startBpm * 100) - f) < 1e-6);
  // None of them: the tempo was cut off at what the deck can play.
  if (factor === undefined) return null;

  const entering = beatTimes(into.grid, entry, rampBeats * factor);
  const entryMs = entering[0] ?? 0;
  const rampEndMs = entering.at(-1) ?? 0;
  // No beat there when the count does not come out whole at half the BPM.
  const fadeEndMs = entering[mixBeats * factor];
  if (fadeEndMs === undefined || (into.durationMs > 0 && fadeEndMs > into.durationMs)) return null;
  // The low band goes over inside the fade, or not at all.
  const lowSwapAtMs = lowSwapBeats !== null && lowSwapBeats < mixBeats ? entering[lowSwapBeats * factor] : undefined;
  const endBpm = (rampBeats * 60_000) / (rampEndMs - entryMs);

  const bpmAt = (n: number) => startBpm + ((endBpm - startBpm) * n) / rampBeats;
  const leave = curveOver(leaving, bpmAt);
  const toCurve = curveOver(entering, (beat) => factor * bpmAt(beat / factor));
  if ([...leave, ...toCurve].some(({ tempo }) => !(tempo >= MIN_TEMPO && tempo <= MAX_TEMPO))) return null;

  // The file's own speed, to the last bit. On an uneven grid the last beat is
  // not quite the average one, and this is a step off it.
  const last = toCurve.at(-1);
  if (last && Math.abs(last.tempo - 1) < 1e-6) last.tempo = 1;
  else toCurve.push({ ms: rampEndMs, tempo: 1 });

  // Up to the mix the outgoing deck keeps the curve it was on.
  const kept = out.curve.filter(({ ms }) => ms < startMs);
  if (Math.abs((leave[0]?.tempo ?? 0) - startTempo) > 1e-9) kept.push({ ms: startMs, tempo: startTempo });
  return {
    startMs,
    entryMs: Math.max(0, entryMs),
    fadeMs: fadeEndMs - entryMs,
    lowSwapMs: lowSwapAtMs === undefined ? null : lowSwapAtMs - entryMs,
    fromCurve: [...kept, ...leave],
    toCurve,
  };
}

/**
 * How the track on `from` goes over into the one on the other deck: on the
 * beat, or, when that cannot be done, one after the other at its own speed.
 * On the beat it is in the last `mixBeats` beats that have a kick, and in the
 * last ones of the track when the kick lasts to the end or the playhead is
 * past them.
 *
 * `mixBeats` is 32, 64, 96 or 128. `lowSwapBeats` is how many beats into the
 * mix the low band goes over to the new track: 16, 32, 64 or 96. Null, or a
 * count that is not below `mixBeats`, leaves the lows alone, and so does a
 * mix that is not on the beat.
 */
export function planMix(
  from: DeckId, out: OutgoingDeck, into: MixDeck, doubleHalf: boolean, mixBeats: number, lowSwapBeats: number | null,
): Mix {
  const entryMs = entryMsOf(into.grid);
  const kickEnd = out.lows ? kickEndMs(out.lows, toTheEnd(out.grid, out.durationMs)) : null;
  const mixBefore = (endMs: number) => syncedMix(out, into, doubleHalf, endMs, mixBeats, lowSwapBeats);
  return {
    from,
    fromLoadId: out.loadId,
    toLoadId: into.loadId,
    ...((kickEnd === null ? null : mixBefore(kickEnd)) ?? mixBefore(out.durationMs) ?? {
      startMs: null, entryMs, fadeMs: 0, lowSwapMs: null, fromCurve: [], toCurve: [{ ms: entryMs, tempo: 1 }],
    }),
  };
}

/** What the choice of the next step is made from. */
export interface AutomixState {
  playing: Readonly<Record<DeckId, boolean>>;
  /** The engine is fading from one deck to the other. */
  mixing: boolean;
  /** A deck whose track is over, or skipped: the next one starts now. */
  handover: DeckId | null;
  /** What each deck holds, one name per load; null for an empty deck. */
  loads: Readonly<Record<DeckId, string | null>>;
  /** The load each deck held when AutoMix went on, or has played since. */
  spent: Readonly<Record<DeckId, string | null>>;
  /** The queue entry AutoMix put on a deck, `byHand` when the user dropped it there. */
  cued: { deck: DeckId; load: string; entryId: string; byHand: boolean } | null;
  queue: readonly QueueEntry[];
}

export type AutomixStep =
  | { kind: "wait" }
  | { kind: "load"; deck: DeckId; entry: QueueEntry }
  | { kind: "mix"; from: DeckId };

/**
 * What AutoMix does next. It needs one deck that plays and one that does not.
 * A track loaded by hand on the silent deck since AutoMix went on is mixed in
 * before the queue goes on. One AutoMix loaded itself stays only while it is
 * still the first of the queue.
 */
export function chooseAutomix(state: AutomixState): AutomixStep {
  const { playing, loads, cued } = state;
  if (state.mixing || (playing.a && playing.b)) return { kind: "wait" };
  const from = playing.a ? "a" : playing.b ? "b" : state.handover;
  if (from === null) return { kind: "wait" };
  const to = otherDeck(from);
  const next = nextUnplayed(state.queue);
  const load = loads[to];
  if (load !== null && load !== state.spent[to]) {
    const own = cued?.deck === to && cued.load === load && !cued.byHand;
    if (!own || cued.entryId === next?.id) return { kind: "mix", from };
  }
  return next === null ? { kind: "wait" } : { kind: "load", deck: to, entry: next };
}
