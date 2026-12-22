/** The mock's own mix, which the browser build and the end-to-end tests stand on. */
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { createMockBackend } from "./backend-mock";
import type { AutomixPlan, Backend } from "./types";

const plan: AutomixPlan = {
  id: 7, from: "a", fromLoadId: 1, toLoadId: 2, startMs: 500, entryMs: 1_000, fadeMs: 1_000,
  fromCurve: [{ ms: 500, tempo: 1 }, { ms: 1_500, tempo: 1.02 }],
  toCurve: [{ ms: 1_000, tempo: 1.02 }, { ms: 2_000, tempo: 1 }],
};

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
