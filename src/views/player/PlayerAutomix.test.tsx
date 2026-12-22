/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";

import { createMockBackend } from "@/ipc/backend-mock";
import { __setBackend } from "@/ipc/client";
import type { DeckEvent, DeckTick, RowDto, Tick } from "@/ipc/types";
import { DEFAULT_PREFERENCES } from "@/lib/preferences";
import { PreferencesProvider } from "@/store/usePreferences";
import { Player, type PlayerProps } from "./Player";

const rate = 44_100;
const emptyDeck: DeckTick = {
  frames: 0, totalFrames: 0, generation: 0, playing: false, loaded: false, loadId: 0,
  tempo: 1, masterTempo: false, keyShift: 0, startInFrames: 0,
  loopInFrames: 0, loopOutFrames: 0, looping: false,
};
const emptyTick: Tick = {
  a: emptyDeck, b: emptyDeck, sampleRate: rate,
  peakLeft: 0, peakRight: 0, master: 1, reduction: 0, shiftsKey: true,
};
const row: RowDto = {
  id: "10000", title: "Mix fixture", trackNo: 1, artist: "", album: "", genre: "", label: "", comment: "",
  bpmX100: 12_000, key: "", durationSec: 40, rating: 0, analysed: 1, dateAdded: "", releaseDate: "",
  hotCues: [], artworkHue: 0, hasArtwork: false,
};
const done = () => Promise.resolve();
const flush = (update: () => void) => act(() => { update(); return done(); });
const commands = {
  deckPlay: vi.fn(done), deckPlayAfter: vi.fn(done), deckPause: vi.fn(done), deckSeek: vi.fn(done), deckTempo: vi.fn(done),
};

interface Stage {
  render: (props: PlayerProps) => Promise<void>;
  buttons: (label: string) => HTMLButtonElement[];
  /** Installs the loaded track, then sends this as the deck's tick. */
  load: () => Promise<void>;
  tick: (deck: Partial<DeckTick>) => Promise<void>;
}

async function onStage(run: (stage: Stage) => Promise<void>) {
  let loadId = 0;
  let onLoad = (_event: DeckEvent) => {};
  let onTick = (_tick: Tick) => {};
  __setBackend({ ...createMockBackend({ trackCount: 4 }),
    deckState: () => Promise.resolve(emptyTick),
    deckLoad: (_, _track, id) => { loadId = id; return done(); },
    deckMasterTempo: done, deckKeyShift: done,
    ...commands,
    trackCues: () => Promise.resolve([]),
    onDeckTick: listener => { onTick = listener; return () => undefined; },
    onDeckEvent: listener => { onLoad = listener; return () => undefined; },
  });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("requestAnimationFrame", () => 1);
  vi.stubGlobal("cancelAnimationFrame", () => undefined);
  const canvas = vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  const tick = (deck: Partial<DeckTick>) => flush(() => onTick({
    ...emptyTick, a: { ...emptyDeck, loaded: true, loadId, generation: 3, totalFrames: rate * 40, ...deck },
  }));
  try {
    await run({
      render: (props) => flush(() => root.render(
        <PreferencesProvider value={{ preferences: DEFAULT_PREFERENCES, update: vi.fn(), reset: vi.fn() }}>
          <Player {...props} />
        </PreferencesProvider>,
      )),
      buttons: (label) => [...host.querySelectorAll<HTMLButtonElement>(`button[aria-label="${label}"]`)],
      load: async () => {
        await flush(() => onLoad({ deck: "a", loadId, totalFrames: rate * 40, sampleRate: rate, message: null }));
        await tick({});
      },
      tick,
    });
  } finally {
    await flush(() => root.unmount());
    host.remove();
    canvas.mockRestore();
    vi.unstubAllGlobals();
    __setBackend(null);
  }
}

it("draws AUTOMIX next to PLAY QUEUE, and keeps one of each while they are switched", async () => {
  const errors = vi.spyOn(console, "error").mockImplementation(() => undefined);
  try {
    await onStage(async ({ render, buttons }) => {
      const onAutomix = vi.fn();
      const props: PlayerProps = { track: row, dual: true, onPlayQueue: vi.fn(), onAutomix };
      for (const [playQueue, automix] of [[false, false], [false, true], [true, false], [false, false]] as const) {
        await render({ ...props, playQueue, automix });
        const [queue, ...moreQueues] = buttons("Play queue");
        const [mix, ...moreMixes] = buttons("Automix");
        expect([...moreQueues, ...moreMixes]).toEqual([]);
        expect(queue?.nextElementSibling).toBe(mix);
        expect(queue?.getAttribute("aria-pressed")).toBe(String(playQueue));
        expect(mix?.getAttribute("aria-pressed")).toBe(String(automix));
        expect(mix?.disabled).toBe(false);
      }
      await flush(() => buttons("Automix")[0]?.click());
      expect(onAutomix).toHaveBeenCalledTimes(1);
    });
    // Two children of one name are reported here, and only here.
    expect(errors.mock.calls.filter(([message]) => String(message).includes("same key"))).toEqual([]);
  } finally {
    errors.mockRestore();
  }
});

it("cannot switch AUTOMIX on without a second player", async () => {
  await onStage(async ({ render, buttons }) => {
    const onAutomix = vi.fn();
    await render({ track: row, onPlayQueue: vi.fn(), onAutomix });
    expect(buttons("Automix")[0]?.disabled).toBe(true);
    await flush(() => buttons("Automix")[0]?.click());
    expect(onAutomix).not.toHaveBeenCalled();
    // Play queue works with one player.
    expect(buttons("Play queue")[0]?.disabled).toBe(false);
  });
});

it("switches BEAT SYNC off while AUTOMIX keeps the decks together", async () => {
  await onStage(async ({ render, buttons }) => {
    const onSyncToggle = vi.fn();
    const props: PlayerProps = { track: row, dual: true, onSyncToggle };
    await render(props);
    expect(buttons("Beat sync")[0]?.disabled).toBe(false);
    await render({ ...props, syncLocked: true });
    expect(buttons("Beat sync")[0]?.disabled).toBe(true);
    await flush(() => buttons("Beat sync")[0]?.click());
    expect(onSyncToggle).not.toHaveBeenCalled();
  });
});

it("shows a deck the engine starts and stops by itself, and sends it nothing", async () => {
  await onStage(async ({ render, buttons, load, tick }) => {
    await render({ track: row, dual: true, syncLocked: true });
    await load();
    expect(buttons("Play")).toHaveLength(1);
    for (const command of Object.values(commands)) command.mockClear();

    await tick({ playing: true, frames: rate, tempo: 0.98, ramping: true });
    expect(buttons("Pause")).toHaveLength(1);
    await tick({ playing: true, frames: 2 * rate, tempo: 0.99, ramping: true });
    await tick({ playing: false, frames: 3 * rate, tempo: 1, ramping: false });
    expect(buttons("Play")).toHaveLength(1);
    for (const command of Object.values(commands)) expect(command).not.toHaveBeenCalled();
  });
});
