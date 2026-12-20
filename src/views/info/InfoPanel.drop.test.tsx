/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { __setBackend } from "@/ipc/client";
import type { Backend, DeviceTrackSource, DropAuto, DropOverride, RowDto, TrackDrop } from "@/ipc/types";
import { DEFAULT_PREFERENCES } from "@/lib/preferences";
import { PreferencesProvider } from "@/store/usePreferences";
import { InfoPanel } from "./InfoPanel";

declare global {
  var IS_REACT_ACT_ENVIRONMENT: boolean;
}

/** Hover explanations only exist with tooltips on. */
const WITH_TOOLTIPS = { ...DEFAULT_PREFERENCES, view: { ...DEFAULT_PREFERENCES.view, tooltips: true } };

let host: HTMLDivElement;
let root: Root;

const track: RowDto = {
  id: "18969", trackNo: 4, title: "Synthetic Track", artist: "Synthetic Artist", album: "", genre: "", label: "",
  comment: "", bpmX100: 13_800, key: "Fm", durationSec: 200, rating: 0, analysed: 1, dateAdded: "", releaseDate: "",
  hotCues: [], artworkHue: 40, hasArtwork: false,
};

const settle = async () => {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 10));
  });
};

/** A track 200 s (2000 tenths) long. */
const answer = (auto: DropAuto, override: DropOverride | null = null): TrackDrop => ({
  supported: true, reason: null, lengthTenths: 2000, auto, override, saved: true, generation: 1,
});

const setTrackDrop = vi.fn();
const resetTrackDrop = vi.fn();
const trackDrop = vi.fn();

const draw = (row: RowDto, generation: number) => {
  act(() => {
    root.render(
      <PreferencesProvider value={{ preferences: WITH_TOOLTIPS, update: () => {}, reset: () => {} }}>
        <InfoPanel
          track={row}
          selection={[row.id]}
          readOnly={false}
          libraryGeneration={generation}
          onRate={() => {}}
          onComment={() => {}}
          onEdit={async () => {}}
        />
      </PreferencesProvider>,
    );
  });
};

const show = async (current: TrackDrop, row: RowDto = track) => {
  trackDrop.mockResolvedValue(current);
  setTrackDrop.mockImplementation((_id: string, hasDrop: boolean, tenths: number | null) =>
    Promise.resolve(answer(current.auto, hasDrop && tenths !== null ? { hasDrop, tenths } : { hasDrop: false })));
  resetTrackDrop.mockImplementation(() => Promise.resolve(answer(current.auto)));
  draw(row, 0);
  await settle();
  act(() => {
    host.querySelector<HTMLButtonElement>("#info-tab-info")?.click();
  });
  await settle();
};

const checkbox = () => host.querySelector<HTMLInputElement>("#info-field-hasDrop")!;
const time = () => host.querySelector<HTMLInputElement>("#info-field-dropTime")!;
const reset = () => [...host.querySelectorAll("button")].find((b) => b.textContent === "Reset to auto")!;

const type = async (text: string, key = "Enter") => {
  const input = time();
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  act(() => {
    input.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
  });
  await settle();
};

beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  setTrackDrop.mockReset();
  resetTrackDrop.mockReset();
  trackDrop.mockReset();
  __setBackend({
    trackDetails: () => Promise.reject(new Error("the row's fields stand in")),
    trackPlaylists: () => Promise.resolve([]),
    trackLookups: () => Promise.resolve({ keys: [], genres: [], myTagCategories: [] }),
    logStatusMessage: vi.fn(() => Promise.resolve()),
    trackDrop,
    setTrackDrop,
    resetTrackDrop,
  } as unknown as Backend);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  __setBackend(null);
});

describe("manual drop correction in the Info tab", () => {
  it("checks the box and shows the time when the automatic outcome is a drop", async () => {
    await show(answer({ outcome: "drop", tenths: 905 }));
    expect(checkbox().checked).toBe(true);
    expect(time().value).toBe("01:30.5");
    expect(time().disabled).toBe(false);
  });

  it("leaves the box unchecked and the time empty and disabled when there is no drop", async () => {
    await show(answer({ outcome: "noDrop" }));
    expect(checkbox().checked).toBe(false);
    expect(time().value).toBe("");
    expect(time().disabled).toBe(true);
  });

  it("treats a track that is not analysed as unchecked with an empty field", async () => {
    await show(answer({ outcome: "notAnalysed" }));
    expect(checkbox().checked).toBe(false);
    expect(checkbox().disabled).toBe(false);
    expect(time().value).toBe("");
  });

  it("disables the time field after the user unticks the box, and stores no drop", async () => {
    await show(answer({ outcome: "drop", tenths: 905 }));
    act(() => checkbox().click());
    await settle();
    expect(setTrackDrop).toHaveBeenCalledWith("18969", false, null);
    expect(checkbox().checked).toBe(false);
    expect(time().disabled).toBe(true);
  });

  it("enables Reset to auto only when there is a correction", async () => {
    await show(answer({ outcome: "drop", tenths: 905 }));
    expect(reset().disabled).toBe(true);
    act(() => root.unmount());
    root = createRoot(host);
    await show(answer({ outcome: "drop", tenths: 905 }, { hasDrop: true, tenths: 600 }));
    expect(reset().disabled).toBe(false);
    expect(time().value).toBe("01:00.0");
    act(() => reset().click());
    await settle();
    expect(resetTrackDrop).toHaveBeenCalledWith("18969");
    expect(reset().disabled).toBe(true);
    expect(time().value).toBe("01:30.5");
  });

  it("restores the last time when a track is unticked and ticked again", async () => {
    await show(answer({ outcome: "drop", tenths: 905 }));
    act(() => checkbox().click());
    await settle();
    expect(setTrackDrop).toHaveBeenLastCalledWith("18969", false, null);
    act(() => checkbox().click());
    await settle();
    expect(setTrackDrop).toHaveBeenLastCalledWith("18969", true, 905);
    expect(checkbox().checked).toBe(true);
  });

  it("ticks a track whose correction says no drop with the automatic time", async () => {
    await show(answer({ outcome: "drop", tenths: 905 }, { hasDrop: false }));
    expect(checkbox().checked).toBe(false);
    act(() => checkbox().click());
    await settle();
    expect(setTrackDrop).toHaveBeenCalledWith("18969", true, 905);
  });

  it("accepts a time equal to the track length", async () => {
    await show(answer({ outcome: "drop", tenths: 905 }));
    await type("03:20.0");
    expect(setTrackDrop).toHaveBeenCalledWith("18969", true, 2000);
  });

  it("rejects negative and malformed times without a call", async () => {
    await show(answer({ outcome: "drop", tenths: 905 }));
    for (const text of ["-0:05.0", "1:99", "", "1:30.55"]) {
      await type(text);
      expect(time().value, text).toBe("01:30.5");
      expect(time().getAttribute("aria-invalid"), text).toBe("true");
    }
    expect(setTrackDrop).not.toHaveBeenCalled();
  });

  it("makes no call and restores the value on Escape", async () => {
    await show(answer({ outcome: "drop", tenths: 905 }));
    await type("02:00.0", "Escape");
    expect(setTrackDrop).not.toHaveBeenCalled();
    expect(time().value).toBe("01:30.5");
    expect(time().getAttribute("aria-invalid")).toBeNull();
  });

  it("treats typing the exact automatic time without a correction as a no-op", async () => {
    await show(answer({ outcome: "drop", tenths: 905 }));
    // A different spelling of the same time, so the input really changes.
    await type("1:30.5");
    expect(setTrackDrop).not.toHaveBeenCalled();
    expect(time().value).toBe("01:30.5");
  });

  it("keeps a pending tick when the library generation changes", async () => {
    await show(answer({ outcome: "noDrop" }));
    act(() => checkbox().click());
    await settle();
    draw(track, 1);
    await settle();
    expect(trackDrop).toHaveBeenCalledTimes(2);
    expect(checkbox().checked).toBe(true);
    expect(time().disabled).toBe(false);
  });

  it("shows a note and a generic hover when the correction cannot be read", async () => {
    trackDrop.mockRejectedValue({ kind: "internal", message: "boom" });
    draw(track, 0);
    await settle();
    act(() => {
      host.querySelector<HTMLButtonElement>("#info-tab-info")?.click();
    });
    await settle();
    expect(checkbox().disabled).toBe(true);
    expect(host.querySelector("[role=status]")?.textContent).toContain("could not be read or saved");
    expect(host.querySelector("[data-unsupported]")?.getAttribute("title")).toContain("not available");
  });

  it("stores a valid time as tenths of a second", async () => {
    await show(answer({ outcome: "drop", tenths: 905 }));
    await type("02:03.4");
    expect(setTrackDrop).toHaveBeenCalledWith("18969", true, 1234);
    expect(time().value).toBe("02:03.4");
  });

  it("keeps the previous value and explains when the input is not a valid time", async () => {
    await show(answer({ outcome: "drop", tenths: 905 }));
    await type("nonsense");
    expect(setTrackDrop).not.toHaveBeenCalled();
    expect(time().value).toBe("01:30.5");
    expect(time().getAttribute("aria-invalid")).toBe("true");
    expect(time().title).toContain("Not a valid time");
    // Beyond the track's length (200 s) is invalid too.
    await type("03:21.0");
    expect(setTrackDrop).not.toHaveBeenCalled();
    expect(time().value).toBe("01:30.5");
  });

  it("waits for a valid time when a track without a drop is ticked", async () => {
    await show(answer({ outcome: "noDrop" }));
    act(() => checkbox().click());
    await settle();
    expect(setTrackDrop).not.toHaveBeenCalled();
    expect(checkbox().checked).toBe(true);
    expect(time().disabled).toBe(false);
    await type("00:45.0");
    expect(setTrackDrop).toHaveBeenCalledWith("18969", true, 450);
  });

  it("disables everything for a track the backend does not support", async () => {
    await show({ ...answer({ outcome: "notAnalysed" }), supported: false, reason: "looseFile", lengthTenths: 0 });
    expect(checkbox().disabled).toBe(true);
    expect(time().disabled).toBe(true);
    expect(reset().disabled).toBe(true);
    expect(host.querySelector("[data-unsupported]")?.getAttribute("title")).toContain("not in the collection");
  });

  it("makes no call for a device track and shows the block disabled", async () => {
    const source = { path: "/Volumes/TEST", format: "pdb" } as unknown as DeviceTrackSource;
    await show(answer({ outcome: "drop", tenths: 905 }), { ...track, deviceSource: source });
    expect(trackDrop).not.toHaveBeenCalled();
    expect(checkbox().disabled).toBe(true);
    expect(time().disabled).toBe(true);
    expect(host.querySelector("[data-unsupported]")?.getAttribute("title"))
      .toBe("Drops can only be corrected for tracks in the collection.");
  });
});
