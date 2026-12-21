import { expect, it } from "vitest";

import { nativeMenuLabels } from "./nativeMenu";

it("sends every native menu label through the active translator", () => {
  const labels = nativeMenuLabels((source) => `translated:${source}`);

  expect(labels.File).toBe("translated:File");
  expect(labels.Edit).toBe("translated:Edit");
  expect(labels.Track).toBe("translated:Track");
  expect(labels["Analyze Track"]).toBe("translated:Analyze Track");
  expect(labels["Locate track loaded on deck"]).toBe("translated:Locate track loaded on deck");
  expect(labels.View).toBe("translated:View");
  expect(labels.Help).toBe("translated:Help");
  expect(labels["Report bug…"]).toBe("translated:Report bug…");
  expect(labels.Playlist).toBe("translated:Playlist");
  expect(labels["Sort Items"]).toBe("translated:Sort Items");
  expect(labels["Analysis Lock On"]).toBe("translated:Analysis Lock On");
  expect(labels["Export a playlist to a file for music apps (*.m3u8)"])
    .toBe("translated:Export a playlist to a file for music apps (*.m3u8)");
  expect(labels["Import Traktor collection (nml)…"]).toBe("translated:Import Traktor collection (nml)…");
  expect(labels["Export Collection for Traktor (nml)…"]).toBe("translated:Export Collection for Traktor (nml)…");
  expect(labels["Write into Traktor collection…"]).toBe("translated:Write into Traktor collection…");
  expect(labels["All Duplicates…"]).toBe("translated:All Duplicates…");
  expect(labels["About rbxtrakt"]).toBe("translated:About rbxtrakt");
  expect(labels["Hide rbxtrakt"]).toBe("translated:Hide rbxtrakt");
  expect(labels["Quit rbxtrakt"]).toBe("translated:Quit rbxtrakt");
  expect(labels).not.toHaveProperty("About rbxport");
  expect(Object.keys(labels)).toHaveLength(65);
});
