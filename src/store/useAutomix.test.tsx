/**
 * @vitest-environment jsdom
 *
 * AutoMix's controller against an engine that is a tick and a log. Frames are
 * milliseconds here: the sample rate is 1000.
 */
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { __setBackend } from "@/ipc/client";
import type { AutomixPlan, Backend, DeckId, DeckTick, RowDto, Tick } from "@/ipc/types";
import { otherDeck } from "@/lib/automix";
import { forgetDetailWaveform } from "@/lib/detailWaveformCache";
import type { BeatGrid } from "@/lib/player";
import { markPlayed, type QueueEntry } from "@/lib/playQueue";
import { registerDeck } from "@/lib/scripting";
import { useAutomix } from "./useAutomix";
import { confirmedLoads } from "./useLoadedTracks";

declare global { var IS_REACT_ACT_ENVIRONMENT: boolean; }

/** 200 beats of 500 ms from 0 for the track that plays, of 480 ms from 250 for the others. */
const LENGTH = 100_000;
const gridFor = (id: string): BeatGrid => {
  const beats = Array.from({ length: 200 }, (_, n) => n);
  return {
    times: Uint32Array.from(beats, (n) => (id === "playing" ? n * 500 : 250 + n * 480)),
    numbers: Uint8Array.from(beats, (n) => (n % 4) + 1),
    tempos: new Uint16Array(200),
  };
};
const row = (id: string) => ({ id, title: id, artist: "" }) as RowDto;
const entry = (id: string): QueueEntry => ({ id: `q-${id}`, row: row(id), played: false });

interface View {
  on: boolean;
  queue: readonly QueueEntry[];
  tracks: Record<DeckId, RowDto | null>;
  intents: Record<DeckId, number>;
  /** Preferences › AutoMix: the length of a mix, and where the low band goes over. */
  mixBeats: number;
  lowSwapBeats: number | null;
}

const silent: DeckTick = {
  frames: 0, totalFrames: 0, generation: 0, playing: false, loaded: false, loadId: 0, tempo: 1,
  masterTempo: false, keyShift: 0, startInFrames: 0, loopInFrames: 0, loopOutFrames: 0, looping: false,
  ended: false, ramping: false,
};

let host: HTMLDivElement;
let root: Root;
let view: View;
let setView: (change: (view: View) => View) => void;
let skipNext: (deck: DeckId) => boolean;
let cueNext: (deck: DeckId, entry: QueueEntry) => boolean;
let engine: Tick;
let listeners: Set<(tick: Tick) => void>;
let subscriptions: number;
/** Every command the controller sent, in order. */
let log: string[];
let plans: AutomixPlan[];
/** Every load it asked for, as deck and track. */
let loads: string[];
/** Tracks whose file is missing, and tracks the deck cannot open. */
let refused: Set<string>;
let broken: Set<string>;
let gate: Promise<void>;
/** Whether the engine keeps a plan it is given. */
let holdsPlans: boolean;
/** The three-band detail waveform of a track; none unless a test gives one. */
let waves: Map<string, Uint8Array>;
let nextLoadId: number;

const setDeck = (deck: DeckId, change: Partial<DeckTick>) => {
  engine = { ...engine, [deck]: { ...engine[deck], ...change } };
};
const say = (text: string) => { log.push(text); return Promise.resolve(); };

const backend = {
  onDeckTick: (listener: (tick: Tick) => void) => {
    subscriptions += 1;
    listeners.add(listener);
    return () => { listeners.delete(listener); };
  },
  deckState: () => Promise.resolve(engine),
  deckTempo: (deck: DeckId, tempo: number) => {
    setDeck(deck, { tempo, ramping: false });
    return say(`tempo ${deck} ${tempo}`);
  },
  deckSeek: (deck: DeckId, ms: number) => {
    setDeck(deck, { frames: ms });
    return say(`seek ${deck} ${ms}`);
  },
  deckPlay: (deck: DeckId) => { setDeck(deck, { playing: true, ended: false }); return say(`play ${deck}`); },
  deckPause: (deck: DeckId) => { setDeck(deck, { playing: false }); return say(`pause ${deck}`); },
  setCrossfade: (position: number) => { engine = { ...engine, crossfade: position }; return say(`crossfade ${position}`); },
  automixArm: (plan: AutomixPlan) => {
    plans.push(plan);
    if (holdsPlans) {
      engine = { ...engine, automixId: plan.id };
      setDeck(otherDeck(plan.from), { ramping: plan.toCurve.length > 1 });
      if (plan.fromCurve.length > 0) setDeck(plan.from, { ramping: true });
    }
    return say("arm");
  },
  automixCancel: () => { engine = { ...engine, automixId: 0 }; return say("cancel"); },
  trackWaveform: (trackId: string) => Promise.resolve(waves.get(trackId) ?? new Uint8Array()),
} as unknown as Backend;

/** What a load does to the app and the engine, by hand or by AutoMix. */
function give(deck: DeckId, track: RowDto) {
  if (!broken.has(track.id)) {
    const loadId = nextLoadId++;
    confirmedLoads.set(deck, [track.id, loadId]);
    setDeck(deck, { ...silent, loaded: true, loadId, totalFrames: LENGTH });
  }
  setView((now) => ({
    ...now,
    tracks: { ...now.tracks, [deck]: track },
    intents: { ...now.intents, [deck]: now.intents[deck] + 1 },
  }));
}

function Harness({ start }: { start: View }) {
  const [state, setState] = useState(start);
  view = state;
  setView = setState;
  ({ skipNext, cueNext } = useAutomix({
    on: state.on,
    queue: state.queue,
    tracks: state.tracks,
    intents: state.intents,
    doubleHalf: true,
    mixBeats: state.mixBeats,
    lowSwapBeats: state.lowSwapBeats,
    deck: (deck) => {
      const track = state.tracks[deck];
      return track === null ? null : {
        bpmX100: track.id === "playing" ? 12_000 : 12_500, position: 0, grid: gridFor(track.id), gridTrackId: track.id,
      };
    },
    load: async (deck, track) => {
      loads.push(`${deck} ${track.id}`);
      await gate;
      if (refused.has(track.id)) return "refused";
      give(deck, track);
      return "loaded";
    },
    onPlayed: (id) => setState((now) => ({ ...now, queue: markPlayed(now.queue, [id]) })),
  }));
  return null;
}

const settle = async () => { for (let n = 0; n < 20; n++) await Promise.resolve(); };
/** Changes the engine's state and sends it as a tick, `times` over. */
async function tick(a: Partial<DeckTick> = {}, b: Partial<DeckTick> = {}, times = 1) {
  setDeck("a", a);
  setDeck("b", b);
  for (let n = 0; n < times; n++) {
    await act(async () => {
      for (const listener of listeners) listener(engine);
      await settle();
    });
  }
}
const change = (update: (view: View) => View) => act(async () => { setView(update); await settle(); });
const played = () => view.queue.filter((item) => item.played).map((item) => item.id);

/** With a mix of 32 beats that leaves the lows alone, unless `preferences` says otherwise. */
async function start(queue: readonly QueueEntry[], on = true, preferences: Partial<View> = {}) {
  const tracks = { a: row("playing"), b: null };
  await act(async () => {
    root.render(<Harness start={{ on, queue, tracks, intents: { a: 0, b: 0 }, mixBeats: 32, lowSwapBeats: null, ...preferences }} />);
    await settle();
  });
}

beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  engine = {
    a: { ...silent, loaded: true, loadId: 1, totalFrames: LENGTH, playing: true }, b: silent, sampleRate: 1000,
    peakLeft: 0, peakRight: 0, master: 1, reduction: 0, shiftsKey: true,
    crossfade: 0.5, automixId: 0, automixRunning: false,
  };
  listeners = new Set();
  subscriptions = 0;
  log = [];
  plans = [];
  loads = [];
  refused = new Set();
  broken = new Set();
  gate = Promise.resolve();
  holdsPlans = true;
  waves = new Map();
  nextLoadId = 2;
  confirmedLoads.set("a", ["playing", 1]);
  __setBackend(backend);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  confirmedLoads.clear();
  // The waveforms are kept by track for the whole file.
  forgetDetailWaveform("playing");
  __setBackend(null);
  vi.useRealTimers();
});

it("loads the next track at once, arms the mix near its start and goes on with the queue on the freed deck", async () => {
  await start([entry("one"), entry("two")]);
  await tick({ frames: 10_000 });
  expect(loads).toEqual(["b one"]);
  // Ready on its first downbeat, and not played before it starts.
  await tick({ frames: 10_100 });
  expect(log).toEqual(["tempo b 1", "seek b 250"]);
  await tick({ frames: 53_900 }, {}, 3);
  expect(plans).toEqual([]);
  expect(played()).toEqual([]);

  // From 30 s before the start, once two ticks agree, and only once.
  await tick({ frames: 54_100 });
  expect(plans).toEqual([]);
  await tick({ frames: 54_200 }, {}, 5);
  expect(plans).toHaveLength(1);
  expect(plans[0]).toMatchObject({
    from: "a", fromLoadId: 1, toLoadId: 2,
    startMs: expect.closeTo(84_000, 3), entryMs: expect.closeTo(250, 3), fadeMs: expect.closeTo(15_360, 3), lowSwapMs: null,
  });
  expect(played()).toEqual([]);

  // The engine starts it: marked played, and nothing sent.
  log = [];
  engine = { ...engine, automixRunning: true };
  await tick({ frames: 90_000 }, { playing: true, frames: 6_000 }, 2);
  expect(played()).toEqual(["q-one"]);
  expect(loads).toHaveLength(1);

  // The engine stops the old deck, which takes the track after.
  engine = { ...engine, automixId: 0, automixRunning: false };
  await tick({ playing: false, ramping: false, frames: 100_000 }, { frames: 16_000 });
  expect(log).toEqual([]);
  expect(loads).toEqual(["b one", "a two"]);
  await tick({}, { frames: 16_100 });
  expect(log).toEqual(["tempo a 1", "seek a 250"]);
  // One subscription through every render of this.
  expect(subscriptions).toBe(1);
});

it("mixes into the last 32 beats that have a kick, not the last ones of the track", async () => {
  // A kick on the first 160 of the 200 beats: 75 columns a beat, three bytes a column.
  const bands = new Uint8Array(15_000 * 3);
  for (let beat = 0; beat < 160; beat++) bands[beat * 75 * 3] = 100;
  waves.set("playing", bands);
  await start([entry("one")]);
  await tick({ frames: 40_000 }, {}, 8);
  expect(plans).toHaveLength(1);
  expect(plans[0]).toMatchObject({ from: "a", startMs: expect.closeTo(64_000, 3), fadeMs: expect.closeTo(15_360, 3) });
});

it("arms the mix with the length and the low swap of the preferences", async () => {
  await start([entry("one")], true, { mixBeats: 64, lowSwapBeats: 16 });
  // 64 beats start at 68 s, so the plan goes out from 38 s.
  await tick({ frames: 37_900 }, {}, 4);
  expect(plans).toEqual([]);
  await tick({ frames: 38_100 }, {}, 3);
  expect(plans).toHaveLength(1);
  expect(plans[0]).toMatchObject({
    from: "a", startMs: expect.closeTo(68_000, 3), entryMs: expect.closeTo(250, 3),
    fadeMs: expect.closeTo(30_720, 3), lowSwapMs: expect.closeTo(7_680, 3),
  });
  // The tempo takes twice the 64 beats to reach the new track's own.
  expect(plans[0]?.toCurve.at(-1)).toEqual({ ms: expect.closeTo(250 + 128 * 480, 3), tempo: 1 });
});

it("sends a new plan when a preference changes before the mix has started, and none once it runs", async () => {
  await start([entry("one")]);
  await tick({ frames: 60_000 }, {}, 4);
  expect(plans).toHaveLength(1);
  expect(plans[0]).toMatchObject({ startMs: expect.closeTo(84_000, 3), fadeMs: expect.closeTo(15_360, 3), lowSwapMs: null });
  log = [];

  // The low swap goes on: the same mix with a place for it, under a new id.
  await change((now) => ({ ...now, lowSwapBeats: 16 }));
  await tick({}, {}, 3);
  expect(plans).toHaveLength(2);
  expect(plans[1]).toMatchObject({
    startMs: expect.closeTo(84_000, 3), fadeMs: expect.closeTo(15_360, 3), lowSwapMs: expect.closeTo(7_680, 3),
  });
  expect(plans[1]?.id).not.toBe(plans[0]?.id);

  // A longer mix starts earlier, here still ahead of the playhead.
  await change((now) => ({ ...now, mixBeats: 64 }));
  await tick({}, {}, 3);
  expect(plans).toHaveLength(3);
  expect(plans[2]).toMatchObject({
    startMs: expect.closeTo(68_000, 3), fadeMs: expect.closeTo(30_720, 3), lowSwapMs: expect.closeTo(7_680, 3),
  });
  // The engine replaces a mix that has not started, so nothing is taken back in between.
  expect(log).toEqual(["arm", "arm"]);

  // A mix that runs is the engine's: what changes now is for the next one.
  engine = { ...engine, automixRunning: true };
  await tick({ frames: 70_000 }, { playing: true, frames: 2_000 });
  await change((now) => ({ ...now, mixBeats: 32, lowSwapBeats: null }));
  await tick({}, {}, 3);
  expect(plans).toHaveLength(3);
  expect(log).toEqual(["arm", "arm"]);
});

it("plans the next mix on the ramp that the deck is still on", async () => {
  await start([entry("one"), entry("two")]);
  await tick({ frames: 60_000 }, {}, 4);
  engine = { ...engine, automixRunning: true };
  await tick({ frames: 90_000 }, { playing: true, frames: 6_000 });
  engine = { ...engine, automixId: 0, automixRunning: false };
  // Moved by hand to where its own mix is near, with its ramp not over.
  await tick({ playing: false, ramping: false }, { frames: 60_000, tempo: 0.99 }, 5);
  const [first, second] = plans;
  expect(second).toMatchObject({ from: "b", fromLoadId: 2, toLoadId: 3 });
  expect(second?.fromCurve.slice(0, 2)).toEqual(first?.toCurve.slice(0, 2));
});

it("sends a mix again when the engine does not hold it, with growing patience", async () => {
  holdsPlans = false;
  await start([entry("one")]);
  await tick({ frames: 60_000 }, {}, 2);
  // Two to agree and three to wait.
  await tick({}, {}, 5);
  expect(plans).toHaveLength(2);
  await tick({}, {}, 5);
  expect(plans).toHaveLength(2);
  await tick({}, {}, 1);
  expect(plans).toHaveLength(3);
  expect(new Set(plans.map((plan) => plan.id)).size).toBe(3);
});

it("starts from the short wait again once the engine has held the plan", async () => {
  await start([entry("one")]);
  await tick({ frames: 60_000 }, {}, 4);
  expect(plans).toHaveLength(1);
  // A tempo by hand, each time, takes the plan back in the engine.
  for (let lost = 1; lost <= 4; lost++) {
    engine = { ...engine, automixId: 0 };
    await tick({}, {}, 3);
    expect(plans).toHaveLength(1 + lost);
    await tick();
  }
});

it("takes the mix back when AutoMix goes off before it starts, and arms it again after", async () => {
  await start([entry("one")]);
  await tick({ frames: 60_000 }, {}, 4);
  expect(plans).toHaveLength(1);
  log = [];
  await change((now) => ({ ...now, on: false }));
  await tick({}, {}, 3);
  // The outgoing deck's curve is the engine's to end.
  expect(log).toEqual(["cancel", "tempo b 1"]);
  expect(played()).toEqual([]);

  await change((now) => ({ ...now, on: true }));
  await tick({}, {}, 3);
  expect(plans).toHaveLength(2);
  expect(loads).toEqual(["b one"]);
});

it("lets a mix that runs finish when AutoMix goes off, and loads nothing after it", async () => {
  await start([entry("one"), entry("two")]);
  await tick({ frames: 60_000 }, {}, 4);
  engine = { ...engine, automixRunning: true };
  await tick({ frames: 90_000 }, { playing: true });
  log = [];
  await change((now) => ({ ...now, on: false }));
  await tick({}, {}, 2);
  engine = { ...engine, automixId: 0, automixRunning: false };
  await tick({ playing: false, ramping: false }, {}, 3);
  expect(log).toEqual([]);
  expect(loads).toEqual(["b one"]);
});

it("mixes in a track loaded by hand first and leaves it where it was put", async () => {
  await start([entry("one")]);
  await act(async () => { give("b", row("by-hand")); await settle(); });
  await tick({ frames: 60_000 }, {}, 3);
  expect(loads).toEqual([]);
  expect(log).toEqual(["arm"]);
  expect(plans[0]).toMatchObject({ toLoadId: 2 });
  engine = { ...engine, automixRunning: true };
  await tick({ frames: 90_000 }, { playing: true });
  expect(played()).toEqual([]);
});

it("replaces a track that was on the silent deck before AutoMix went on", async () => {
  await start([entry("one")], false);
  await act(async () => { give("b", row("old")); await settle(); });
  await tick({}, {}, 2);
  expect(loads).toEqual([]);
  await change((now) => ({ ...now, on: true }));
  await tick();
  expect(loads).toEqual(["b one"]);
});

it("loads the queue's new first entry when that changes, and takes back the mix into the old one", async () => {
  await start([entry("one")]);
  await tick({ frames: 60_000 }, {}, 4);
  log = [];
  await change((now) => ({ ...now, queue: [entry("two"), ...now.queue] }));
  await tick();
  expect(loads).toEqual(["b one", "b two"]);
  expect(log[0]).toBe("cancel");
  await tick({}, {}, 4);
  expect(plans.at(-1)).toMatchObject({ toLoadId: 3 });
  expect(played()).toEqual([]);
});

it("marks an entry that will not load as played and goes on with the next", async () => {
  refused.add("missing");
  await start([entry("missing"), entry("two")]);
  await tick();
  expect(played()).toEqual(["q-missing"]);
  await tick();
  expect(loads).toEqual(["b missing", "b two"]);
});

it("does the same with a track the deck cannot open", async () => {
  broken.add("broken");
  const off = registerDeck("b", {
    track: () => view.tracks.b?.id ?? null, idle: () => true, playing: () => false, togglePlay: () => undefined,
    error: () => (view.tracks.b?.id === "broken" ? "cannot be read" : null),
  });
  try {
    await start([entry("broken"), entry("two")]);
    await tick({}, {}, 4);
    expect(played()).toEqual(["q-broken"]);
    expect(loads).toEqual(["b broken", "b two"]);
  } finally {
    off();
  }
});

it.each([
  [["one", "two"], ["b one", "a two"]],
  [["one"], ["b one"]],
])("does not load what has just started again when one track simply follows the other: %j", async (ids, expected) => {
  await start(ids.map(entry));
  await tick({ frames: 10_000 }, {}, 3);
  // The engine starts the new track where the old one ran out, in one tick.
  setDeck("a", { playing: false, ended: true, frames: LENGTH });
  setDeck("b", { playing: true });
  await act(async () => {
    // Twice, the second one before React has drawn the first one's mark.
    for (const listener of listeners) { listener(engine); listener(engine); }
    await settle();
  });
  await tick({}, {}, 2);
  expect(played()).toEqual(["q-one"]);
  expect(loads).toEqual(expected);
});

it("counts the waiting track as played when it is started by hand and ends first", async () => {
  await start([entry("one"), entry("two")]);
  await tick({ frames: 10_000 }, {}, 3);
  await tick({}, { playing: true });
  expect(played()).toEqual([]);
  await tick({}, { playing: false, ended: true, frames: LENGTH });
  expect(played()).toEqual(["q-one"]);
  expect(loads).toEqual(["b one", "b two"]);
});

it("leaves a track loaded by hand over the waiting one alone, and that one's entry unplayed", async () => {
  await start([entry("one"), entry("two")]);
  await tick({ frames: 10_000 }, {}, 3);
  log = [];
  await act(async () => { give("b", row("by-hand")); await settle(); });
  await tick({}, {}, 2);
  expect(log).toEqual([]);
  await act(async () => { expect(skipNext("b")).toBe(true); await settle(); });
  expect(played()).toEqual([]);
  await tick();
  expect(loads).toEqual(["b one", "b one"]);
});

it("mixes in a queue entry dropped on the silent deck before the queue goes on", async () => {
  await start([entry("one"), entry("two")]);
  await tick({ frames: 10_000 }, {}, 3);
  expect(cueNext("a", entry("two"))).toBe(false);
  await act(async () => { expect(cueNext("b", entry("two"))).toBe(true); await settle(); });
  await tick({ frames: 60_000 }, {}, 4);
  expect(loads).toEqual(["b one", "b two"]);
  expect(plans.at(-1)).toMatchObject({ toLoadId: 3 });
  expect(played()).toEqual([]);
  expect(log.some((line) => line.startsWith("play"))).toBe(false);

  engine = { ...engine, automixRunning: true };
  await tick({ frames: 90_000 }, { playing: true });
  expect(played()).toEqual(["q-two"]);
  engine = { ...engine, automixId: 0, automixRunning: false };
  await tick({ playing: false, ramping: false });
  expect(loads).toEqual(["b one", "b two", "a one"]);
});

it("comes through a reset of the audio device with the same track waiting", async () => {
  await start([entry("one"), entry("two")]);
  await tick({ frames: 60_000 }, {}, 4);
  log = [];
  // A new engine with empty decks, then the same tracks loaded into it again.
  confirmedLoads.clear();
  engine = { ...engine, a: silent, b: silent, automixId: 0 };
  await tick({}, {}, 2);
  expect(log).toEqual(["cancel"]);
  confirmedLoads.set("a", ["playing", 10]);
  confirmedLoads.set("b", ["one", 11]);
  const again = { loaded: true, totalFrames: LENGTH };
  await tick({ ...again, loadId: 10, frames: 60_000 }, { ...again, loadId: 11 }, 2);
  expect(plans).toHaveLength(1);
  await tick({ playing: true }, {}, 3);
  expect(plans).toHaveLength(2);
  expect(plans[1]).toMatchObject({ fromLoadId: 10, toLoadId: 11 });
  expect(loads).toEqual(["b one"]);
  expect(played()).toEqual([]);
});

it("starts a next track that loads after the last one ended", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  let open!: () => void;
  gate = new Promise((resolve) => { open = resolve; });
  await start([entry("one")]);
  await tick({ frames: 99_900 });
  await tick({ frames: LENGTH, playing: false, ended: true });
  const wait = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); await settle(); });
  await wait(1_000);
  expect(log.filter((line) => line !== "cancel")).toEqual([]);
  await act(async () => { open(); await settle(); });
  await wait(1_000);
  expect(log.slice(-5)).toEqual(["cancel", "tempo b 1", "seek b 250", "crossfade 1", "play b"]);
  await tick();
  expect(played()).toEqual(["q-one"]);
});

it("does nothing at the end of a track with an empty queue", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  await start([]);
  await tick({ frames: 99_900 });
  await tick({ frames: LENGTH, playing: false, ended: true });
  await act(async () => { await vi.advanceTimersByTimeAsync(2_000); });
  expect(loads).toEqual([]);
  expect(log).toEqual([]);
});

it("starts the next track at once for the next-track button on the deck that plays", async () => {
  await start([entry("one"), entry("two")]);
  await tick({ frames: 10_000 }, {}, 3);
  log = [];
  expect(skipNext("a")).toBe(true);
  await tick({}, {}, 2);
  expect(log).toEqual(["cancel", "tempo b 1", "seek b 250", "crossfade 1", "play b", "pause a"]);
  await tick();
  expect(played()).toEqual(["q-one"]);
  expect(loads).toEqual(["b one", "a two"]);
});

it("passes over the waiting track for the next-track button on the silent deck", async () => {
  await start([entry("one"), entry("two")]);
  await tick({ frames: 10_000 }, {}, 3);
  await act(async () => { expect(skipNext("b")).toBe(true); await settle(); });
  await tick();
  expect(played()).toEqual(["q-one"]);
  expect(loads).toEqual(["b one", "b two"]);
});

it("leaves the next-track button to the queue while no deck plays or AutoMix is off", async () => {
  await start([entry("one")]);
  await tick({ playing: false });
  expect(skipNext("a")).toBe(false);
  await change((now) => ({ ...now, on: false }));
  await tick({ playing: true });
  expect(skipNext("a")).toBe(false);
});
