/** The mock's own mix, which the browser build and the end-to-end tests stand on. */
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { createMockBackend } from "./backend-mock";
import type { AutomixPlan, Backend } from "./types";

const plan: AutomixPlan = {
  id: 7, from: "a", fromLoadId: 1, toLoadId: 2, startMs: 500, entryMs: 1_000, fadeMs: 1_000, lowSwapMs: null,
  fromCurve: [{ ms: 500, tempo: 1 }, { ms: 1_500, tempo: 1.02 }],
  toCurve: [{ ms: 1_000, tempo: 1.02 }, { ms: 2_000, tempo: 1 }],
};
/** The same mix with the low band going over 450 ms into the new track: between the clock's steps at 400 and 500. */
const swap: AutomixPlan = { ...plan, lowSwapMs: 450 };

let backend: Backend;
beforeEach(async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "performance"] });
  backend = createMockBackend({ trackCount: 4, latencyMs: 0 });
  await backend.deckLoad("a", "100000", 1);
  await backend.deckLoad("b", "100001", 2);
  await backend.deckPlay("a");
});
afterEach(() => { vi.useRealTimers(); });

it("starts the other deck at the place planned, fades to it and stops the first", async () => {
  await backend.automixArm(plan);
  expect(await backend.deckState()).toMatchObject({
    automixId: 7, automixRunning: false, crossfade: 0.5, b: { playing: false, frames: 44_100, tempo: 1.02, ramping: true },
  });
  vi.advanceTimersByTime(1_000);
  let now = await backend.deckState();
  expect(now).toMatchObject({ automixRunning: true, a: { playing: true }, b: { playing: true } });
  expect(now.crossfade).toBeCloseTo(0.75, 5);
  expect(now.b.tempo).toBeCloseTo(1.01, 5);
  vi.advanceTimersByTime(600);
  now = await backend.deckState();
  expect(now).toMatchObject({ automixId: 0, automixRunning: false, crossfade: 1, a: { playing: false }, b: { playing: true, tempo: 1, ramping: false } });
});

it("lets a hand on the crossfader end the fade, and the stop with it", async () => {
  await backend.automixArm(plan);
  vi.advanceTimersByTime(1_000);
  await backend.setCrossfade(0.2);
  vi.advanceTimersByTime(1_000);
  expect(await backend.deckState()).toMatchObject({ automixId: 0, crossfade: 0.2, a: { playing: true }, b: { playing: true } });
});

it("takes back a mix that has not started and leaves a running one alone", async () => {
  await backend.automixArm(plan);
  await backend.automixCancel();
  vi.advanceTimersByTime(1_000);
  expect(await backend.deckState()).toMatchObject({ automixId: 0, a: { tempo: 1, ramping: false }, b: { playing: false } });

  await backend.deckSeek("a", 0);
  await backend.automixArm({ ...plan, id: 8 });
  vi.advanceTimersByTime(1_000);
  await backend.automixCancel();
  expect(await backend.deckState()).toMatchObject({ automixId: 8, automixRunning: true });
});

it("refuses a plan for a track the deck does not hold", async () => {
  await expect(backend.automixArm({ ...plan, toLoadId: 9 })).rejects.toBeInstanceOf(Error);
});

it("brings the new track in without its low end, hands the low band over at the place planned and leaves no kill behind", async () => {
  await backend.automixArm(swap);
  // Armed is not started: nothing is killed yet.
  expect(await backend.deckState()).toMatchObject({ a: { lowKill: false }, b: { lowKill: false } });
  vi.advanceTimersByTime(500);
  expect(await backend.deckState()).toMatchObject({ automixRunning: true, a: { lowKill: false }, b: { playing: true, lowKill: true } });
  vi.advanceTimersByTime(400);
  expect(await backend.deckState()).toMatchObject({ a: { lowKill: false }, b: { lowKill: true } });
  vi.advanceTimersByTime(100);
  expect(await backend.deckState()).toMatchObject({ automixRunning: true, a: { lowKill: true }, b: { lowKill: false } });
  vi.advanceTimersByTime(600);
  expect(await backend.deckState()).toMatchObject({ automixId: 0, crossfade: 1, a: { playing: false, lowKill: false }, b: { lowKill: false } });
});

it.each<[string, () => Promise<void>]>([
  ["a hand on the crossfader", () => backend.setCrossfade(0.2)],
  ["a pause of the incoming deck", () => backend.deckPause("b")],
  ["another track on the incoming deck", () => backend.deckLoad("b", "100002", 3)],
])("puts the kill back when the mix ends early: %s", async (_, end) => {
  await backend.automixArm(swap);
  vi.advanceTimersByTime(700);
  expect(await backend.deckState()).toMatchObject({ automixRunning: true, b: { lowKill: true } });
  await end();
  vi.advanceTimersByTime(100);
  expect(await backend.deckState()).toMatchObject({ automixId: 0, automixRunning: false, a: { playing: true, lowKill: false }, b: { lowKill: false } });
});

it.each<[string, number, boolean]>([
  ["the kill it had before the mix, while the low band has not gone over", 700, true],
  ["its low on, once the low band has gone over", 1_000, false],
])("gives the outgoing channel the kill it had before the mix, and the incoming one %s", async (_, ms, killed) => {
  // The incoming channel's low was killed by hand before the mix came.
  await backend.setChannelKill("b", "low", true);
  await backend.automixArm(swap);
  vi.advanceTimersByTime(ms);
  expect(await backend.deckState()).toMatchObject({ automixRunning: true, a: { lowKill: !killed }, b: { lowKill: killed } });
  await backend.setCrossfade(0.2);
  expect(await backend.deckState()).toMatchObject({ automixId: 0, a: { lowKill: false }, b: { lowKill: killed } });
});

it.each<[string, () => Promise<void>]>([
  ["a pause of the incoming deck", () => backend.deckPause("b")],
  ["another track on the incoming deck", () => backend.deckLoad("b", "100002", 3)],
  ["a preview", () => backend.previewPlay("100003", 0)],
])("ends a running mix when the last deck stops and no clock step follows: %s", async (_, stop) => {
  await backend.automixArm(swap);
  vi.advanceTimersByTime(700);
  await backend.deckPause("a");
  expect(await backend.deckState()).toMatchObject({ automixRunning: true, b: { playing: true, lowKill: true } });
  await stop();
  expect(await backend.deckState()).toMatchObject({
    automixId: 0, automixRunning: false, a: { playing: false, lowKill: false }, b: { playing: false, lowKill: false },
  });
});

it("ends the mix when the incoming track runs out before the fade does, and finishes it when it runs out after", async () => {
  const { b, sampleRate } = await backend.deckState();
  const totalMs = (b.totalFrames / sampleRate) * 1000;
  // 600 ms of the incoming track are left: it runs out 0.6 s into a fade of 1 s.
  await backend.automixArm({ ...swap, entryMs: totalMs - 600 });
  vi.advanceTimersByTime(1_300);
  expect(await backend.deckState()).toMatchObject({
    automixId: 0, automixRunning: false, a: { playing: true, lowKill: false }, b: { ended: true, lowKill: false },
  });

  // 980 ms are left and the fade takes 950: the track ends in the clock step that ends the fade.
  await backend.deckSeek("a", 0);
  await backend.setCrossfade(0.5);
  await backend.automixArm({ ...swap, id: 8, entryMs: totalMs - 980, fadeMs: 950 });
  vi.advanceTimersByTime(1_700);
  expect(await backend.deckState()).toMatchObject({
    automixId: 0, crossfade: 1, a: { playing: false, lowKill: false }, b: { ended: true, lowKill: false },
  });
});

it("mixes from deck B to deck A the same way, the low band going over to deck A", async () => {
  await backend.deckPause("a");
  await backend.deckPlay("b");
  await backend.automixArm({ ...swap, from: "b", fromLoadId: 2, toLoadId: 1 });
  vi.advanceTimersByTime(500);
  expect(await backend.deckState()).toMatchObject({ automixRunning: true, a: { playing: true, lowKill: true }, b: { lowKill: false } });
  vi.advanceTimersByTime(500);
  const now = await backend.deckState();
  expect(now).toMatchObject({ automixRunning: true, a: { lowKill: false }, b: { lowKill: true } });
  expect(now.crossfade).toBeCloseTo(0.25, 5);
  vi.advanceTimersByTime(600);
  expect(await backend.deckState()).toMatchObject({
    automixId: 0, crossfade: 0, a: { playing: true, lowKill: false }, b: { playing: false, lowKill: false },
  });
});

it("leaves a low kill to the hand that moved it, and fades on", async () => {
  await backend.automixArm(swap);
  vi.advanceTimersByTime(600);
  // On and off again on the outgoing deck: it is where the mix left it, and no longer the mix's.
  await backend.setChannelKill("a", "low", true);
  await backend.setChannelKill("a", "low", false);
  vi.advanceTimersByTime(400);
  expect(await backend.deckState()).toMatchObject({ a: { lowKill: false }, b: { lowKill: false } });
  // The incoming deck's low killed again after it came on: it stays killed past the end.
  await backend.setChannelKill("b", "low", true);
  vi.advanceTimersByTime(600);
  expect(await backend.deckState()).toMatchObject({
    automixId: 0, crossfade: 1, a: { playing: false, lowKill: false }, b: { playing: true, lowKill: true },
  });
});

it("touches no kill for a mix without a low swap, and reports the low kill alone", async () => {
  await backend.setChannelKill("a", "low", true);
  await backend.setChannelKill("b", "high", true);
  await backend.automixArm(plan);
  vi.advanceTimersByTime(1_000);
  expect(await backend.deckState()).toMatchObject({ automixRunning: true, a: { lowKill: true }, b: { lowKill: false } });
  vi.advanceTimersByTime(600);
  expect(await backend.deckState()).toMatchObject({ automixId: 0, a: { lowKill: true }, b: { lowKill: false } });
});

it("touches no kill for a plan that does not say where the low band goes over", async () => {
  const { lowSwapMs: _, ...bare } = plan;
  await backend.automixArm(bare as AutomixPlan);
  vi.advanceTimersByTime(700);
  expect(await backend.deckState()).toMatchObject({ automixRunning: true, a: { lowKill: false }, b: { lowKill: false } });
});

it("touches no kill for a mix that is taken back before it starts", async () => {
  await backend.automixArm(swap);
  await backend.automixCancel();
  vi.advanceTimersByTime(1_000);
  expect(await backend.deckState()).toMatchObject({ automixId: 0, a: { lowKill: false }, b: { playing: false, lowKill: false } });
});
