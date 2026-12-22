/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { Tick } from "@/ipc/types";
import { runCommand } from "@/lib/commands";
import { DEFAULT_PREFERENCES } from "@/lib/preferences";
import { PreferencesProvider } from "@/store/usePreferences";
import { MixerStrip, type MixerStripProps } from "./MixerStrip";

declare global { var IS_REACT_ACT_ENVIRONMENT: boolean; }

const setChannelKill = vi.fn((_deck: string, _band: string, _killed: boolean) => Promise.resolve());
const setChannelTrim = vi.fn((_deck: string, _trim: number) => Promise.resolve());
const setCrossfade = vi.fn((_position: number) => Promise.resolve());
const tickListeners = new Set<(tick: Tick) => void>();
const onDeckTick = (listener: (tick: Tick) => void) => {
  tickListeners.add(listener);
  return () => { tickListeners.delete(listener); };
};
vi.mock("@/ipc/client", () => ({
  getBackend: () => Promise.resolve({ setChannelKill, setChannelTrim, setCrossfade, onDeckTick }),
}));

let host: HTMLDivElement;
let root: Root;

function render(overrides: Record<string, { key: string; shiftKey?: boolean }>, strip = true, props: MixerStripProps = {}) {
  const preferences = { ...DEFAULT_PREFERENCES, keyboard: { ...DEFAULT_PREFERENCES.keyboard, overrides } };
  act(() => root.render(
    <PreferencesProvider value={{ preferences, update: vi.fn(), reset: vi.fn() }}>
      {strip ? <MixerStrip {...props} /> : null}
    </PreferencesProvider>,
  ));
}

/** Mounts the strip and forgets the flat channel it sends on the way in. */
async function mount(overrides: Record<string, { key: string; shiftKey?: boolean }>) {
  render(overrides);
  await act(async () => {});
  for (const fn of [setChannelKill, setChannelTrim, setCrossfade]) fn.mockClear();
}

beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  for (const fn of [setChannelKill, setChannelTrim, setCrossfade]) fn.mockClear();
});
afterEach(() => { act(() => root.unmount()); host.remove(); });

const press = (init: KeyboardEventInit) =>
  act(() => { window.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, ...init })); });

it("toggles the assigned deck's band kill from the keyboard", async () => {
  await mount({ "a.eqKillLow": { key: "z" }, "b.eqKillHigh": { key: "u" } });
  press({ key: "z" });
  await act(async () => {});
  expect(setChannelKill).toHaveBeenCalledWith("a", "low", true);
  press({ key: "z" });
  await act(async () => {});
  expect(setChannelKill).toHaveBeenLastCalledWith("a", "low", false);
  press({ key: "u" });
  await act(async () => {});
  expect(setChannelKill).toHaveBeenLastCalledWith("b", "high", true);
});

it("does nothing while the kill keys are unbound", async () => {
  await mount({});
  press({ key: "z" });
  await act(async () => {});
  expect(setChannelKill).not.toHaveBeenCalled();
});

it("kills a band the same way from its command as from its key (#431)", async () => {
  await mount({ "b.eqKillMid": { key: "y" } });
  press({ key: "y" });
  await act(async () => {});
  expect(setChannelKill).toHaveBeenLastCalledWith("b", "mid", true);
  act(() => {
    expect(runCommand("eqKillMid", { scope: "b" })).toBe(true);
  });
  await act(async () => {});
  expect(setChannelKill).toHaveBeenLastCalledWith("b", "mid", false);
  // A held key's repeat is the same one press.
  act(() => {
    runCommand("eqKillMid", { scope: "b", repeat: true });
  });
  await act(async () => {});
  expect(setChannelKill).toHaveBeenCalledTimes(2);
});

/** What the engine was last told for each deck's bands and trim. */
function engine() {
  const kills = new Map<string, boolean>();
  for (const [deck, band, killed] of setChannelKill.mock.calls) kills.set(`${deck}.${band}`, killed);
  const trims = new Map<string, number>();
  for (const [deck, trim] of setChannelTrim.mock.calls) trims.set(deck, trim);
  return { kills, trims, crossfade: setCrossfade.mock.calls.at(-1)?.[0] };
}

it("leaves no band killed in the engine after 2 PLAYER, 1 PLAYER and back (#602)", async () => {
  // rekordbox 7.2.19 resets the 3 BAND EQ of both channels on every layout
  // change (`PlayCuePanel::notifyChangeLayoutExport` @0x100012b40 ->
  // `reset3BandEQ` @0x100012900) and draws the buttons from the engine.
  render({});
  await act(async () => {});
  const low = () => host.querySelectorAll<HTMLButtonElement>("button[aria-pressed]")[2];
  expect(low()?.textContent).toBe("LOW");
  act(() => low()?.click());
  await act(async () => {});
  expect(low()?.getAttribute("aria-pressed")).toBe("true");
  expect(engine().kills.get("a.low")).toBe(true);

  // 1 PLAYER: no strip, and the deck that is left plays flat.
  render({}, false);
  await act(async () => {});
  expect(engine().kills.get("a.low")).toBe(false);
  expect(engine().trims.get("a")).toBe(1);
  expect(engine().crossfade).toBe(0.5);

  // Back to 2 PLAYER: the strip draws LOW unlit, and the engine agrees.
  setChannelKill.mockClear();
  render({});
  await act(async () => {});
  expect(low()?.getAttribute("aria-pressed")).toBe("false");
  for (const deck of ["a", "b"]) {
    for (const band of ["high", "mid", "low"]) expect(engine().kills.get(`${deck}.${band}`)).toBe(false);
  }
});

it("starts the engine flat with the strip, whatever an earlier strip left", async () => {
  render({});
  await act(async () => {});
  expect(setChannelKill).toHaveBeenCalledTimes(6);
  expect(setChannelKill.mock.calls.every(([, , killed]) => killed === false)).toBe(true);
  expect(setChannelTrim).toHaveBeenCalledWith("a", 1);
  expect(setChannelTrim).toHaveBeenCalledWith("b", 1);
});


it("reports rounded crossfader endpoints, the delay, a second move and teardown", () => {
  vi.useFakeTimers();
  const onOffAirChange = vi.fn();
  try {
    render({}, true, { onOffAirChange });
    const slider = host.querySelector<HTMLElement>('[aria-label="Crossfader"]')!;
    Object.defineProperty(slider, "setPointerCapture", { value: vi.fn(), configurable: true });
    vi.spyOn(slider, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 10, 1_023));
    const move = (step: number) => act(() => {
      slider.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, clientY: step }));
    });

    move(4);
    act(() => { vi.advanceTimersByTime(300); });
    expect(onOffAirChange).toHaveBeenLastCalledWith(null);
    move(3);
    act(() => { vi.advanceTimersByTime(299); });
    expect(onOffAirChange).toHaveBeenLastCalledWith(null);
    act(() => { vi.advanceTimersByTime(1); });
    expect(onOffAirChange).toHaveBeenLastCalledWith("b");
    move(1019);
    expect(onOffAirChange).toHaveBeenLastCalledWith(null);
    move(1020);
    expect(onOffAirChange).toHaveBeenLastCalledWith(null);
    move(1021);
    expect(onOffAirChange).toHaveBeenLastCalledWith("a");
    move(512);
    move(1020);
    move(512);
    act(() => { vi.advanceTimersByTime(300); });
    expect(onOffAirChange).toHaveBeenLastCalledWith(null);
    move(1020);
    render({}, false);
    act(() => { vi.advanceTimersByTime(300); });
    expect(onOffAirChange).toHaveBeenLastCalledWith(null);
  } finally {
    vi.useRealTimers();
  }
});

/** A deck tick with the crossfader where the engine has it. */
const engineAt = (crossfade?: number) => act(() => {
  for (const listener of tickListeners) listener((crossfade === undefined ? {} : { crossfade }) as Tick);
});
const fader = () => host.querySelector<HTMLElement>('[aria-label="Crossfader"]')!;

it("follows a crossfader the engine moves, and sends none of it back", async () => {
  const onCrossfade = vi.fn();
  render({}, true, { onCrossfade });
  await act(async () => {});
  engineAt(0.5);
  setCrossfade.mockClear();

  engineAt(0.75);
  expect(fader().getAttribute("aria-valuenow")).toBe("0.75");
  expect(onCrossfade).toHaveBeenLastCalledWith(0.75);
  engineAt(1);
  expect(fader().getAttribute("aria-valuenow")).toBe("1");
  // An engine that does not say leaves the handle where it is.
  engineAt();
  expect(fader().getAttribute("aria-valuenow")).toBe("1");
  await act(async () => {});
  expect(setCrossfade).not.toHaveBeenCalled();
});

it("keeps a move by hand while ticks from before it still come in", async () => {
  render({});
  await act(async () => {});
  engineAt(0.5);
  engineAt(0.75);
  act(() => { fader().dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true })); });
  await act(async () => {});
  expect(setCrossfade).toHaveBeenLastCalledWith(0.7);
  engineAt(0.76);
  expect(fader().getAttribute("aria-valuenow")).toBe("0.7");
  // The engine keeps it as an f32.
  engineAt(Math.fround(0.7));
  engineAt(0.72);
  expect(fader().getAttribute("aria-valuenow")).toBe("0.72");
});

it("follows the engine again when a sent position is never reported back", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const onOffAirChange = vi.fn();
    render({}, true, { onOffAirChange });
    await act(async () => {});
    engineAt(0.5);
    act(() => { fader().dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true })); });
    await act(async () => {});
    // A mix put it at deck B before a tick could say 0.45.
    engineAt(1);
    engineAt(1);
    expect(fader().getAttribute("aria-valuenow")).toBe("0.45");
    engineAt(1);
    expect(fader().getAttribute("aria-valuenow")).toBe("1");
    act(() => { vi.advanceTimersByTime(300); });
    expect(onOffAirChange).toHaveBeenLastCalledWith("a");
  } finally {
    vi.useRealTimers();
  }
});

it("stops listening with the strip", async () => {
  render({});
  await act(async () => {});
  expect(tickListeners.size).toBe(1);
  render({}, false);
  expect(tickListeners.size).toBe(0);
});

it("reports hard trim mute and clears it when the strip goes away", async () => {
  const onTrimMute = vi.fn();
  render({}, true, { onTrimMute });
  const knob = host.querySelector<HTMLElement>('[aria-label="Deck A gain"]')!;
  Object.defineProperty(knob, "setPointerCapture", { value: vi.fn(), configurable: true });
  await act(() => {
    knob.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, clientY: 0 }));
    knob.dispatchEvent(new MouseEvent("pointermove", { bubbles: true, clientY: 120 }));
    return Promise.resolve();
  });
  expect(setChannelTrim).toHaveBeenCalledWith("a", 0);
  expect(onTrimMute).toHaveBeenCalledWith("a", true);
  onTrimMute.mockClear();
  render({}, false);
  expect(onTrimMute).toHaveBeenCalledWith("a", false);
});
