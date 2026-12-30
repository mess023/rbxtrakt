/**
 * AutoMix's controller: keeps the next track of the queue on the silent deck,
 * and the mix into it in the engine's hands.
 *
 * It works by comparing, on every deck tick, what there should be with what
 * the engine says there is. A load that ends late, a tempo sent after the mix
 * was, a deck moved by hand: each shows up as a difference on the next tick
 * and is put right there, so no command has to arrive in any order. What to
 * do, and the arithmetic of a mix, is in `src/lib/automix.ts`.
 *
 * The engine starts the incoming deck and stops the outgoing one by itself.
 * Only a next track that comes in too late for that is started from here.
 */
import { useEffect, useState } from "react";

import { getBackend } from "@/ipc/client";
import type { AutomixPlan, DeckId, RowDto, TempoPoint, Tick } from "@/ipc/types";
import { chooseAutomix, entryMsOf, lowsOf, otherDeck, planMix, type Mix } from "@/lib/automix";
import { playedToEnd } from "@/lib/continuousPlay";
import { loadDetailWaveform } from "@/lib/detailWaveformCache";
import { markPlayed, type QueueEntry } from "@/lib/playQueue";
import { deckControls } from "@/lib/scripting";
import type { Deck } from "@/lib/sync";
import { useEventCallback } from "./useEventCallback";
import { confirmedLoads } from "./useLoadedTracks";

const DECKS: readonly DeckId[] = ["a", "b"];

/**
 * How long before its start a mix is handed to the engine, in ms of the
 * outgoing track. Not at once: every plan puts the waiting deck back on its
 * entry, and until then a change of tempo or of the queue costs no command.
 */
const ARM_AHEAD_MS = 30_000;

/** How far a deck's own tempo may be from the tick's before it counts as moving. */
const SAME_TEMPO = 1e-3;

/** With no deck playing no ticks come, so a late next track is asked for at this pace. */
const HANDOVER_STEP_MS = 200;
const HANDOVER_STEPS = 75;

/** Ticks before a plan that the engine does not hold is sent again, the first time. */
const PATIENCE = 3;

/**
 * What became of a load: on the deck, refused (a missing file, said in the
 * status bar), or another load came in between.
 */
export type AutomixLoad = "loaded" | "refused" | "other";

export interface AutomixOptions {
  on: boolean;
  queue: readonly QueueEntry[];
  /** The track each deck was given, and the count of loads it had. */
  tracks: Readonly<Record<DeckId, RowDto | null>>;
  intents: Readonly<Record<DeckId, number>>;
  /** Preferences › Advanced: a track at double or half the BPM matches. */
  doubleHalf: boolean;
  /** Preferences › AutoMix: how many beats a mix takes, 32, 64, 96 or 128. */
  mixBeats: number;
  /** How many beats into a mix the low band goes over, 16, 32, 64 or 96; null when that is off. */
  lowSwapBeats: number | null;
  /** The deck as BEAT SYNC reads it: its grid and its BPM. */
  deck: (deck: DeckId) => Deck | null;
  load: (deck: DeckId, row: RowDto) => Promise<AutomixLoad>;
  /** A queue entry has started, or would not load. */
  onPlayed: (entryId: string) => void;
}

interface Wanted {
  mix: Mix;
  /** The tempo the outgoing deck is on without this mix. */
  base: readonly TempoPoint[];
}

interface Memory {
  tick: Tick | null;
  spent: Record<DeckId, string | null>;
  cued: { deck: DeckId; load: string; entryId: string; byHand: boolean } | null;
  /** Entries marked played while the queue's own mark is on its way through React. */
  marked: Set<string>;
  /** The cued load that has been put on its first downbeat. */
  placed: number | null;
  /** A load of ours. `intent` is the deck's load count once React has it. */
  loading: { deck: DeckId; intent: number | null } | null;
  /** Ticks in a row on which the cued deck said that it cannot play its track. */
  failed: number;
  /** What was wanted on the last tick: acted on when this one agrees. */
  settled: string | null;
  /** The plan last sent, while it has not started. */
  held: { plan: AutomixPlan; key: string; tries: number; patience: number } | null;
  /** The curve each deck was given, by its load. */
  curves: Record<DeckId, { loadId: number; points: readonly TempoPoint[] } | null>;
  handover: { deck: DeckId; skip: boolean } | null;
  /** The low end of the track that plays, by waveform column; empty until it is read. */
  lows: { key: string; columns: Uint8Array } | null;
}

let lastPlanId = 0;

export function useAutomix({
  on, queue, tracks, intents, doubleHalf, mixBeats, lowSwapBeats, deck, load, onPlayed,
}: AutomixOptions) {
  // Kept across renders and never drawn, so it is changed in place.
  const [memory] = useState<Memory>(() => ({
    tick: null, spent: { a: null, b: null }, cued: null, marked: new Set(), placed: null, loading: null, failed: 0,
    settled: null, held: null, curves: { a: null, b: null }, handover: null, lows: null,
  }));

  /** One name per load of a deck: the same track loaded again is another one. */
  const loadName = (d: DeckId) => {
    const track = tracks[d];
    return track === null ? null : `${intents[d]}:${track.id}`;
  };

  /** The engine's load of the track the deck was given, or null while it is not ready. */
  const readyLoad = (tick: Tick, d: DeckId): number | null => {
    const owner = confirmedLoads.get(d) ?? null;
    if (owner === null || owner[0] !== tracks[d]?.id || !tick[d].loaded) return null;
    return (tick[d].loadId ?? owner[1]) === owner[1] ? owner[1] : null;
  };

  /** The deck with the grid of the track it was given, or null while that is read. */
  const readyDeck = (d: DeckId): Deck | null => {
    const found = deck(d);
    return found !== null && found.gridTrackId === tracks[d]?.id ? found : null;
  };

  const mark = (entryId: string) => {
    memory.marked.add(entryId);
    onPlayed(entryId);
  };

  const loadEntry = (to: DeckId, entry: QueueEntry, byHand = false) => {
    const intent = intents[to] + 1;
    const job: NonNullable<Memory["loading"]> = { deck: to, intent: null };
    memory.loading = job;
    void load(to, entry.row).catch((): AutomixLoad => "refused").then((result) => {
      if (result === "loaded") {
        memory.cued = { deck: to, load: `${intent}:${entry.row.id}`, entryId: entry.id, byHand };
        memory.failed = 0;
        // The deck's new track is on its way through React: nothing is
        // decided until it is there.
        job.intent = intent;
        return;
      }
      if (memory.loading === job) memory.loading = null;
      if (result === "refused") mark(entry.id);
    });
  };

  const arm = (wanted: Wanted, key: string, tries: number) => {
    const plan: AutomixPlan = { id: ++lastPlanId, ...wanted.mix };
    memory.held = { plan, key, tries, patience: PATIENCE * 2 ** Math.min(tries, 6) };
    memory.curves[plan.from] = { loadId: plan.fromLoadId, points: wanted.base };
    memory.curves[otherDeck(plan.from)] = { loadId: plan.toLoadId, points: plan.toCurve };
    // A refused plan is not held by the engine, so a later tick sends it again.
    void getBackend().then((backend) => backend.automixArm(plan)).catch(() => undefined);
  };

  /**
   * Takes the plan back, and the waiting deck off its curve. The outgoing
   * deck's curve is the engine's to end, where the mix would have started: a
   * tempo sent from here would stop a ramp of the mix before halfway.
   */
  const withdraw = () => {
    const held = memory.held;
    memory.held = null;
    void (async () => {
      const backend = await getBackend();
      await backend.automixCancel();
      if (held === null) return;
      const to = otherDeck(held.plan.from);
      const now = await backend.deckState();
      // It started after all, or the next plan is on its way.
      if (now[to].playing || memory.held !== null) return;
      if (now[to].loadId === held.plan.toLoadId && now[to].ramping !== false) await backend.deckTempo(to, 1);
    })().catch(() => undefined);
  };

  /** Whether the engine still has the plan and the curves that came with it. */
  const holds = (tick: Tick, { id, from, fromCurve, toCurve }: AutomixPlan) =>
    tick.automixId === id &&
    (fromCurve.length < 2 || tick[from].ramping !== false) &&
    (toCurve.length < 2 || tick[otherDeck(from)].ramping !== false);

  const reconcile = (tick: Tick, wanted: Wanted | null) => {
    const held = memory.held;
    if (wanted === null) {
      memory.settled = null;
      if (tick.automixRunning !== true && (held !== null || (tick.automixId ?? 0) !== 0)) withdraw();
      return;
    }
    const key = JSON.stringify(wanted.mix);
    const settled = memory.settled === key;
    memory.settled = key;
    if (!settled) return;
    if (held?.key !== key) {
      arm(wanted, key, 0);
      return;
    }
    if (holds(tick, held.plan)) {
      // Whatever made it drop the last one is over.
      held.tries = 0;
      held.patience = PATIENCE;
      return;
    }
    held.patience -= 1;
    if (held.patience <= 0) arm(wanted, key, held.tries + 1);
  };

  /**
   * What the planner finds the end of the kick in: the track's three-band
   * detail waveform, or its colour detail when it has no three bands. Read
   * once for a load and its grid; until it is there the mix is planned at the
   * track's end.
   */
  const lowEnd = (key: string, trackId: string): Uint8Array => {
    const known = memory.lows;
    if (known !== null && known.key === key) return known.columns;
    const read: NonNullable<Memory["lows"]> = { key, columns: new Uint8Array() };
    memory.lows = read;
    void (async () => {
      for (const kind of ["bandsDetail", "colourDetail"] as const) {
        const detail = await loadDetailWaveform(trackId, kind);
        if (detail.length > 0) {
          read.columns = lowsOf(detail, kind);
          return;
        }
      }
    })().catch(() => undefined);
    return read.columns;
  };

  /** The mix out of `from`, "later" before it is time, or "moving" while a tempo is being changed. */
  const planFrom = (tick: Tick, from: DeckId): Wanted | "later" | "moving" => {
    const to = otherDeck(from);
    const fromLoadId = readyLoad(tick, from);
    const toLoadId = readyLoad(tick, to);
    const out = readyDeck(from);
    const into = readyDeck(to);
    if (fromLoadId === null || toLoadId === null || out === null || into === null || tick.sampleRate <= 0) return "later";
    const head = tick[from];
    const tempo = head.tempo > 0 ? head.tempo : 1;
    const curve = memory.curves[from];
    const given = head.ramping === true && curve !== null && curve.loadId === fromLoadId ? curve.points : null;
    if (given === null && Math.abs((out.tempo ?? tempo) - tempo) > SAME_TEMPO) return "moving";
    const base = given ?? [{ ms: 0, tempo }];
    const inMs = (frames: number) => (frames / tick.sampleRate) * 1000;
    const positionMs = inMs(head.frames);
    const durationMs = inMs(head.totalFrames);
    const trackId = tracks[from]?.id ?? "";
    const lows = lowEnd(`${fromLoadId}:${trackId}:${out.grid.times.length}`, trackId);
    const mix = planMix(
      from,
      { loadId: fromLoadId, grid: out.grid, bpmX100: out.bpmX100, durationMs, positionMs, curve: base, lows },
      { loadId: toLoadId, grid: into.grid, bpmX100: into.bpmX100, durationMs: inMs(tick[to].totalFrames) },
      doubleHalf,
      mixBeats,
      lowSwapBeats,
    );
    const early = (mix.startMs ?? durationMs) - positionMs > ARM_AHEAD_MS;
    return early && memory.held?.key !== JSON.stringify(mix) ? "later" : { mix, base };
  };

  /** Starts the next track now, at its own speed: the last one is over, or skipped. */
  const startNow = (to: DeckId, entryMs: number, skip: boolean) => {
    memory.handover = null;
    memory.held = null;
    memory.settled = null;
    void (async () => {
      const backend = await getBackend();
      await backend.automixCancel();
      await backend.deckTempo(to, 1);
      await backend.deckSeek(to, entryMs);
      await backend.setCrossfade(to === "b" ? 1 : 0);
      await backend.deckPlay(to);
      if (skip) await backend.deckPause(otherDeck(to));
    })().catch(() => undefined);
  };

  /** The deck the next track is on cannot play it: the queue goes on past it. */
  const giveUp = (to: DeckId) => {
    memory.failed = 0;
    memory.spent[to] = loadName(to);
    if (memory.cued?.deck === to) {
      mark(memory.cued.entryId);
      memory.cued = null;
    }
  };

  const step = useEventCallback((tick: Tick) => {
    const before = memory.tick;
    memory.tick = tick;
    const mixing = tick.automixRunning === true;
    const alone = tick.a.playing === tick.b.playing ? null : tick.a.playing ? "a" : "b";
    for (const id of memory.marked) {
      if (queue.find((entry) => entry.id === id)?.played !== false) memory.marked.delete(id);
    }

    // The plan has started: from here on it is the engine's.
    const held = memory.held;
    if (held !== null && tick[otherDeck(held.plan.from)].playing && (mixing || !tick[held.plan.from].playing)) {
      memory.held = null;
    }
    for (const d of DECKS) {
      // With both playing by hand none of them counts yet: a waiting track may
      // only be listened to. One that plays to its end has been played.
      const started = (mixing ? tick[d].playing : d === alone) || playedToEnd(before?.[d] ?? null, tick[d]);
      if (!started || readyLoad(tick, d) === null) continue;
      const name = loadName(d);
      memory.spent[d] = name;
      if (memory.cued?.deck === d && memory.cued.load === name) {
        mark(memory.cued.entryId);
        memory.cued = null;
      }
    }

    if (!on || mixing || (alone !== null && !(memory.handover?.skip === true && memory.handover.deck === alone))) {
      memory.handover = null;
    }
    if (on && !tick.a.playing && !tick.b.playing && memory.handover?.skip !== false) {
      const over = DECKS.find((d) => playedToEnd(before?.[d] ?? null, tick[d]));
      if (over !== undefined) {
        // The engine may be starting the next track at this very moment, so
        // nothing is done about it before the next look.
        memory.handover = { deck: over, skip: false };
        void waitForNext().catch(() => { memory.handover = null; });
        return;
      }
    }

    const { loading } = memory;
    if (loading !== null && loading.intent !== null && intents[loading.deck] >= loading.intent) memory.loading = null;
    if (!on || memory.loading !== null) {
      reconcile(tick, null);
      return;
    }

    // Another track was loaded over the one that waited: that entry stays unplayed.
    if (memory.cued !== null && memory.cued.load !== loadName(memory.cued.deck)) memory.cued = null;

    const next = chooseAutomix({
      playing: { a: tick.a.playing, b: tick.b.playing },
      mixing,
      handover: memory.handover?.deck ?? null,
      loads: { a: loadName("a"), b: loadName("b") },
      spent: memory.spent,
      cued: memory.cued,
      // With the marks of this very tick: what has just started is not the next one.
      queue: markPlayed(queue, memory.marked),
    });
    if (next.kind !== "mix") {
      reconcile(tick, null);
      if (next.kind === "load") loadEntry(next.deck, next.entry);
      else memory.handover = null;
      return;
    }

    const to = otherDeck(next.from);
    const toLoad = readyLoad(tick, to);
    const controls = deckControls(to);
    if (toLoad === null && controls?.track() === tracks[to]?.id && controls?.error() != null) {
      // Twice, because an error of the track before is still there for a moment.
      memory.failed += 1;
      if (memory.failed > 1) giveUp(to);
      reconcile(tick, null);
      return;
    }
    memory.failed = 0;
    const into = readyDeck(to);
    if (toLoad !== null && into !== null) {
      const entryMs = entryMsOf(into.grid);
      if (memory.handover !== null) {
        const name = `now:${toLoad}`;
        if (memory.settled === name) startNow(to, entryMs, memory.handover.skip);
        else memory.settled = name;
        return;
      }
      if (memory.cued?.deck === to && memory.placed !== toLoad) {
        memory.placed = toLoad;
        void getBackend().then(async (backend) => {
          await backend.deckTempo(to, 1);
          await backend.deckSeek(to, entryMs);
        }).catch(() => undefined);
        return;
      }
    }
    if (memory.handover !== null) return;
    const wanted = planFrom(tick, next.from);
    if (wanted !== "moving") reconcile(tick, wanted === "later" ? null : wanted);
  });

  /** Goes on looking while no deck plays, until the next track has started. */
  const waitForNext = async () => {
    const backend = await getBackend();
    for (let n = 0; n < HANDOVER_STEPS; n++) {
      await new Promise((resolve) => setTimeout(resolve, HANDOVER_STEP_MS));
      if (memory.handover === null) return;
      step(await backend.deckState());
    }
    memory.handover = null;
  };

  // What the decks hold when AutoMix goes on is not what it mixes in; what is
  // loaded after that is. A track of its own that is still there stays.
  const begin = useEventCallback(() => {
    for (const d of DECKS) {
      const name = loadName(d);
      if (memory.cued?.deck !== d || memory.cued.load !== name) memory.spent[d] = name;
    }
  });
  useEffect(() => {
    if (on) begin();
  }, [on, begin]);

  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    void getBackend().then((backend) => {
      const off = backend.onDeckTick(step);
      if (live) stop = off;
      else off();
    });
    return () => {
      live = false;
      memory.handover = null;
      stop?.();
    };
  }, [step, memory]);

  /**
   * The next-track button on `pressed`. On the deck that plays, the next track
   * starts at once on the other deck, without a mix. On the silent deck, the
   * track that waits there is passed over. False when AutoMix has nothing to
   * do with it: no deck plays, or both do.
   */
  const skipNext = useEventCallback((pressed: DeckId): boolean => {
    const { tick } = memory;
    if (!on || tick === null) return false;
    if (tick.automixRunning === true) return true;
    if (tick.a.playing === tick.b.playing) return false;
    if (tick[pressed].playing) memory.handover = { deck: pressed, skip: true };
    else giveUp(pressed);
    return true;
  });

  /**
   * A queue entry dropped on `deck` while only the other one plays: loaded
   * without starting, and mixed in before the queue goes on. False when it is
   * not that moment.
   */
  const cueNext = useEventCallback((to: DeckId, entry: QueueEntry): boolean => {
    const { tick } = memory;
    if (!on || tick === null || tick[to].playing || !tick[otherDeck(to)].playing) return false;
    loadEntry(to, entry, true);
    return true;
  });
  return { skipNext, cueNext };
}
