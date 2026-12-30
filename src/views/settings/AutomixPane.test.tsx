/**
 * @vitest-environment jsdom
 *
 * The AutoMix pane: the mix length and the low swap, each on a slider that
 * shows its whole scale and the value it is on, the swap point held below the
 * mix length, and the pane's place and Reset to defaults in the window.
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { DEFAULT_PREFERENCES, loadPreferences, type AutomixPreferences } from "@/lib/preferences";
import { DEFAULT_LIMITER } from "@/store/useLimiter";
import { PreferencesProvider, usePreferencesStore } from "@/store/usePreferences";
import { AutomixPane } from "./AutomixPane";
import { Preferences } from "./Preferences";

let host: HTMLDivElement;
let root: Root;
let update: ReturnType<typeof vi.fn>;

function mount(automix: Partial<AutomixPreferences> = {}) {
  const preferences = { ...DEFAULT_PREFERENCES, automix: { ...DEFAULT_PREFERENCES.automix, ...automix } };
  act(() => {
    root.render(
      <PreferencesProvider value={{ preferences, update, reset: () => {} }}>
        <AutomixPane />
      </PreferencesProvider>,
    );
  });
}

/** The whole window on the real store, opened at the pane. */
function WholeWindow() {
  const store = usePreferencesStore();
  return (
    <PreferencesProvider value={store}>
      <Preferences
        windowed
        initialPane="automix"
        summary={null}
        limiter={DEFAULT_LIMITER}
        onLimiterChange={() => {}}
        reduction={0}
        onResetColumns={() => {}}
        onResetLayout={() => {}}
        onClose={() => {}}
      />
    </PreferencesProvider>
  );
}

function slider(label: string): HTMLInputElement {
  const input = host.querySelector<HTMLInputElement>(`input[type="range"][aria-label="${label}"]`);
  if (!input) throw new Error(`no slider "${label}"`);
  return input;
}

/** The numbers under a slider, with the ones that cannot be chosen marked. */
const scale = (label: string) =>
  [...(slider(label).nextElementSibling?.children ?? [])].map((stop) => `${stop.textContent ?? ""}${stop.hasAttribute("data-dim") ? " dim" : ""}`);

/** The value each slider is on, as the pane writes it above the slider. */
const readouts = () => [...host.querySelectorAll("section h4")].map((line) => line.textContent);

const lowSwap = () => host.querySelector<HTMLInputElement>('input[role="switch"]');

/**
 * Moves a range input the way a drag does: set the value, then fire input.
 * Through `valueAsNumber` rather than `value`, which React wraps on the
 * element to tell its own writes from the user's.
 */
function drag(label: string, stop: number) {
  const input = slider(label);
  act(() => {
    input.valueAsNumber = stop;
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  localStorage.clear();
  update = vi.fn();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  localStorage.clear();
  vi.unstubAllGlobals();
});

it("shows both scales, the value each slider is on, and what the terms mean on hover", () => {
  mount();
  expect(readouts()).toEqual(["32 beats", "Swap after 16 beats"]);
  expect(scale("Mix length")).toEqual(["32", "64", "96", "128"]);
  expect(slider("Mix length").value).toBe("0");
  expect(slider("Mix length").getAttribute("aria-valuetext")).toBe("32 beats");
  // A mix of 32 beats has one swap point before its end.
  expect(scale("Low swap point")).toEqual(["16", "32 dim", "64 dim", "96 dim"]);
  expect(slider("Low swap point").getAttribute("aria-valuetext")).toBe("16 beats");

  mount({ mixBeats: 96, lowSwap: true, lowSwapBeats: 64 });
  expect(readouts()).toEqual(["96 beats", "Swap after 64 beats"]);
  expect(slider("Mix length").value).toBe("2");
  expect(slider("Low swap point").value).toBe("2");
  expect(scale("Low swap point")).toEqual(["16", "32", "64", "96 dim"]);

  expect(host.querySelector('section[aria-label="Mix length"]')?.getAttribute("title")).toContain("how many beats the crossfader takes");
  expect(host.querySelector('section[aria-label="Low swap"]')?.getAttribute("title")).toContain("two basslines never sound together");
});

it("sets the mix length in steps of 32 beats", () => {
  mount();
  const length = slider("Mix length");
  expect([length.min, length.max, length.step]).toEqual(["0", "3", "1"]);
  drag("Mix length", 1);
  expect(update).toHaveBeenLastCalledWith("automix", { mixBeats: 64, lowSwapBeats: 16 });
  drag("Mix length", 3);
  expect(update).toHaveBeenLastCalledWith("automix", { mixBeats: 128, lowSwapBeats: 16 });
});

it("has the low swap off by default, and its slider disabled until it is on", () => {
  mount();
  expect(lowSwap()?.checked).toBe(false);
  expect(lowSwap()?.closest("label")?.textContent).toBe("Swap the low band during the mix");
  expect(slider("Low swap point").disabled).toBe(true);
  expect(slider("Mix length").disabled).toBe(false);
  act(() => lowSwap()?.click());
  expect(update).toHaveBeenCalledWith("automix", { lowSwap: true });

  mount({ lowSwap: true });
  expect(lowSwap()?.checked).toBe(true);
  expect(slider("Low swap point").disabled).toBe(false);
  act(() => lowSwap()?.click());
  expect(update).toHaveBeenLastCalledWith("automix", { lowSwap: false });
});

it("sets the swap point, and stops at the last one before the end of the mix", () => {
  mount({ mixBeats: 96, lowSwap: true });
  drag("Low swap point", 1);
  expect(update).toHaveBeenLastCalledWith("automix", { lowSwapBeats: 32 });
  drag("Low swap point", 2);
  expect(update).toHaveBeenLastCalledWith("automix", { lowSwapBeats: 64 });
  // 96 beats is the end of this mix: the highest point before it.
  drag("Low swap point", 3);
  expect(update).toHaveBeenLastCalledWith("automix", { lowSwapBeats: 64 });

  mount({ mixBeats: 128, lowSwap: true });
  drag("Low swap point", 3);
  expect(update).toHaveBeenLastCalledWith("automix", { lowSwapBeats: 96 });
});

it("takes the swap point down to the highest one a shorter mix still has", () => {
  mount({ mixBeats: 128, lowSwap: true, lowSwapBeats: 96 });
  drag("Mix length", 2);
  expect(update).toHaveBeenLastCalledWith("automix", { mixBeats: 96, lowSwapBeats: 64 });
  drag("Mix length", 1);
  expect(update).toHaveBeenLastCalledWith("automix", { mixBeats: 64, lowSwapBeats: 32 });
  drag("Mix length", 0);
  expect(update).toHaveBeenLastCalledWith("automix", { mixBeats: 32, lowSwapBeats: 16 });
  // A longer mix leaves the swap point where it is.
  mount({ mixBeats: 64, lowSwap: true, lowSwapBeats: 32 });
  drag("Mix length", 3);
  expect(update).toHaveBeenLastCalledWith("automix", { mixBeats: 128, lowSwapBeats: 32 });
});

it("sits after DJ System in the window, keeps what is set, and goes back with Reset to defaults", async () => {
  await act(async () => { root.render(<WholeWindow />); await Promise.resolve(); });
  const panes = [...host.querySelectorAll('nav [role="tab"]')];
  // Trimmed: the icons hold spaces between their shapes, which are text too.
  expect(panes.slice(0, 7).map((pane) => pane.textContent?.trim())).toEqual([
    "View", "Audio", "Analysis", "DJ System", "AutoMix", "Keyboard", "Advanced",
  ]);
  expect(panes.find((pane) => pane.getAttribute("aria-selected") === "true")?.textContent?.trim()).toBe("AutoMix");

  drag("Mix length", 3);
  act(() => lowSwap()?.click());
  drag("Low swap point", 3);
  expect(loadPreferences().automix).toEqual({ mixBeats: 128, lowSwap: true, lowSwapBeats: 96 });
  expect(readouts()).toEqual(["128 beats", "Swap after 96 beats"]);

  drag("Mix length", 1);
  expect(loadPreferences().automix).toEqual({ mixBeats: 64, lowSwap: true, lowSwapBeats: 32 });
  expect(readouts()).toEqual(["64 beats", "Swap after 32 beats"]);
  expect(scale("Low swap point")).toEqual(["16", "32", "64 dim", "96 dim"]);

  const reset = [...host.querySelectorAll("button")].find((button) => button.textContent === "Reset to defaults");
  act(() => reset?.click());
  expect(loadPreferences().automix).toEqual(DEFAULT_PREFERENCES.automix);
  expect(readouts()).toEqual(["32 beats", "Swap after 16 beats"]);
  expect(lowSwap()?.checked).toBe(false);
  expect(slider("Low swap point").disabled).toBe(true);
});
