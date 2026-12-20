import { describe, expect, it } from "vitest";

import {
  autoSizeAll,
  reorderTarget,
  autoSizeColumn,
  AVAILABLE_COLUMNS,
  CATALOGUE,
  DEFAULT_VISIBLE,
  EXTRA_COLUMNS,
  FIXED,
  FOLDER_VISIBLE,
  MENU_COLUMNS,
  REQUIRED_COLUMNS,
  defaultLayout,
  folderLayout,
  fullArtworkLayout,
  MAX_COLUMN_WIDTH,
  menuColumns,
  requiredColumns,
  MIN_COLUMN_WIDTH,
  moveColumn,
  resizeColumn,
  resolve,
  sanitise,
  squeezeColumns,
  specOf,
  toggleColumn,
  widthOf,
  type ColumnKey,
  type Layout,
} from "./columns";

describe("the catalogue", () => {
  it("matches the header menu that was captured", () => {
    // Thirty-nine columns, in the menu's order — counted off the capture. If
    // this number moves, the capture and the code have drifted apart. `#` is
    // not among them in rekordbox; this fork lists it first so it can be hidden.
    // RBXport's own columns (#308, then Last Played) follow them.
    const own = ["fileCreated", "lastPlayed"];
    const rekordbox = MENU_COLUMNS.filter((column) => !own.includes(column.key) && column.key !== "trackNo");
    expect(rekordbox).toHaveLength(39);
    expect(rekordbox[0]?.label).toBe("Attribute");
    expect(rekordbox.at(-1)?.label).toBe("Cloud");
    expect(MENU_COLUMNS.slice(-2).map((column) => column.key)).toEqual(own);
    expect(MENU_COLUMNS.slice(4, 9).map((column) => column.label)).toEqual([
      "Track Title", "Release Date", "Artist", "Genre", "Comments",
    ]);
    expect(MENU_COLUMNS[0]?.key).toBe("trackNo");
  });

  it("lets the row number be switched off and on, and keeps it leading", () => {
    expect(FIXED).toEqual(["trackNo"]);
    const hidden = toggleColumn(defaultLayout(), "trackNo");
    expect(hidden.trackNoHidden).toBe(true);
    expect(resolve(hidden).map((c) => c.key)).not.toContain("trackNo");
    const shown = toggleColumn(hidden, "trackNo");
    expect(shown).toEqual(defaultLayout());
    expect(resolve(shown)[0]?.key).toBe("trackNo");
    // It leads, wherever a move tries to put it.
    expect(resolve(moveColumn(defaultLayout(), "trackNo", 5))[0]?.key).toBe("trackNo");
  });

  it("drops a column on the header it was aimed at with the row number hidden", () => {
    const hidden = toggleColumn(defaultLayout(), "trackNo");
    const first = hidden.order[0] as ColumnKey;
    expect(resolve(moveColumn(hidden, first, 3))[3]?.key).toBe(first);
  });

  it("keeps the row number hidden through sanitise, and only when stored as true", () => {
    const hidden = toggleColumn(defaultLayout(), "trackNo");
    expect(sanitise(hidden).trackNoHidden).toBe(true);
    expect(sanitise({ ...defaultLayout(), trackNoHidden: "yes" }).trackNoHidden).toBeUndefined();
  });

  it("keeps Track Title checked and non-hideable while allowing it to move", () => {
    expect(REQUIRED_COLUMNS).toEqual(["title"]);
    const layout = defaultLayout();
    expect(toggleColumn(layout, "title")).toBe(layout);
    expect(moveColumn(layout, "title", 8).order.indexOf("title")).toBe(7);
  });

  it("has no duplicate keys or labels", () => {
    expect(new Set(CATALOGUE.map((c) => c.key)).size).toBe(CATALOGUE.length);
    expect(new Set(CATALOGUE.map((c) => c.label)).size).toBe(CATALOGUE.length);
  });

  it("shows the twelve the menu ticks by default", () => {
    expect(DEFAULT_VISIBLE).toHaveLength(12);
    for (const key of DEFAULT_VISIBLE) {
      expect(specOf(key), key).toBeDefined();
    }
  });

  it("gives every column a usable width", () => {
    for (const column of CATALOGUE) {
      expect(column.width, column.key).toBeGreaterThanOrEqual(MIN_COLUMN_WIDTH);
      expect(column.width, column.key).toBeLessThanOrEqual(MAX_COLUMN_WIDTH);
    }
  });

  it("sorts by every heading rekordbox sorts by the field it shows", () => {
    // rekordbox 7.2.11's `BrowseHeaderManager::isSortableColumn`: everything
    // but Artwork, Preview, My Tag, Attribute and Cloud. Hot Cue is left out
    // here because rekordbox sorts it by Hot Cue Auto Load, which this
    // column does not show. Summary, the whole artwork's, is sortable by
    // `isSortableColumn` but `ListViewSorter::setCompFunc` binds it no
    // comparator, as for Artwork (rekordbox 7.2.19), so it has no order.
    // Preview is sortable here all the same: RBXport orders it by build-up.
    const unsortable = ["attr", "artwork", "summary", "hotCue", "myTag", "cloud"];
    for (const column of CATALOGUE) {
      expect(column.sortable, column.key).toBe(!unsortable.includes(column.key));
    }
  });
});

describe("the File Created column (#308)", () => {
  it("is offered, sorted, and read only when shown", () => {
    const column = specOf("fileCreated");
    expect(column?.label).toBe("File Created");
    expect(column?.sortable).toBe(true);
    expect(DEFAULT_VISIBLE).not.toContain("fileCreated");
    expect(AVAILABLE_COLUMNS).toContain("fileCreated");
    expect(EXTRA_COLUMNS).toContain("fileCreated");
    expect(toggleColumn(defaultLayout(), "fileCreated").order.at(-1)).toBe("fileCreated");
  });
});

describe("the Preview column's build-up sort", () => {
  it("is sorted, asks for the drop when shown, and explains build-up and drop on hover", () => {
    const column = specOf("preview");
    expect(column?.label).toBe("Preview");
    expect(column?.sortable).toBe(true);
    expect(column?.tooltip).toMatch(/sort by build-up/);
    expect(column?.tooltip).toMatch(/the drop: the point where the bass reaches full strength/);
    expect(column?.tooltip).toMatch(/longest build-up, and tracks without a drop, come first/);
    expect(DEFAULT_VISIBLE).toContain("preview");
    expect(EXTRA_COLUMNS).toContain("preview");
    expect(resolve(defaultLayout()).find((spec) => spec.key === "preview")?.tooltip).toBe(column?.tooltip);
    // Its place in the header menu is rekordbox's, unchanged.
    expect(MENU_COLUMNS[2]?.key).toBe("preview");
  });
});

describe("the Last Played column", () => {
  it("is offered last, sorted, read only when shown, and explains its rule on hover", () => {
    const column = specOf("lastPlayed");
    expect(column?.label).toBe("Last Played");
    expect(column?.sortable).toBe(true);
    expect(column?.align).toBe("right");
    expect(column?.tooltip).toMatch(/90 seconds without a break/);
    expect(DEFAULT_VISIBLE).not.toContain("lastPlayed");
    expect(AVAILABLE_COLUMNS).toContain("lastPlayed");
    expect(EXTRA_COLUMNS).toContain("lastPlayed");
    expect(MENU_COLUMNS.at(-1)?.key).toBe("lastPlayed");
    expect(toggleColumn(defaultLayout(), "lastPlayed").order.at(-1)).toBe("lastPlayed");
    expect(resolve(toggleColumn(defaultLayout(), "lastPlayed")).at(-1)?.tooltip).toBe(column?.tooltip);
  });
});

describe("toggleColumn", () => {
  it("hides a visible column", () => {
    const after = toggleColumn(defaultLayout(), "bpm");
    expect(after.order).not.toContain("bpm");
  });

  it("enables columns backed by the requested detail fields", () => {
    const layout = defaultLayout();
    expect(AVAILABLE_COLUMNS).toContain("size");
    expect(toggleColumn(layout, "size").order).toContain("size");
    expect(moveColumn({ order: ["title", "size"], widths: {} }, "size", 1).order)
      .toEqual(["size", "title"]);
  });

  it("appends one that belongs after everything visible", () => {
    // Genre sits past Release Date in the menu, so the end is its place.
    expect(toggleColumn(defaultLayout(), "genre").order.at(-1)).toBe("genre");
  });

  it("round-trips", () => {
    const start = defaultLayout();
    const there = toggleColumn(start, "album");
    const back = toggleColumn(there, "album");
    expect(back.order).toEqual(start.order);
  });

  it("ignores a key that is not a column", () => {
    const start = defaultLayout();
    expect(toggleColumn(start, "nope" as ColumnKey)).toBe(start);
  });

  it("does not mutate the layout it was given", () => {
    const start = defaultLayout();
    const before = [...start.order];
    toggleColumn(start, "bpm");
    expect(start.order).toEqual(before);
  });
});

describe("moveColumn", () => {
  it("moves a column left and right", () => {
    // `to` counts the rendered headers, which lead with the fixed row number,
    // so a drop on header 4 is order position 3. Getting this offset wrong
    // stopped the drag reordering anything at all.
    const start = defaultLayout();
    const first = start.order[0] as ColumnKey;
    const moved = moveColumn(start, first, 3 + FIXED.length);
    expect(moved.order[3]).toBe(first);
    expect(moved.order).toHaveLength(start.order.length);
  });

  it("puts a column where the header it was dropped on sits", () => {
    // The end-to-end meaning: resolve() and moveColumn() must agree on what
    // position 4 refers to.
    const start = defaultLayout();
    const key = start.order[0] as ColumnKey;
    const moved = resolve(moveColumn(start, key, 4));
    expect(moved[4]?.key).toBe(key);
  });

  it("clamps a target past either end", () => {
    const start = defaultLayout();
    const key = start.order[2] as ColumnKey;
    expect(moveColumn(start, key, -10).order[0]).toBe(key);
    expect(moveColumn(start, key, 999).order.at(-1)).toBe(key);
  });

  it("keeps every column", () => {
    const start = defaultLayout();
    const moved = moveColumn(start, "bpm", 0);
    expect([...moved.order].sort()).toEqual([...start.order].sort());
  });

  it("ignores a column that is not visible", () => {
    const start = defaultLayout();
    expect(moveColumn(start, "genre", 0)).toBe(start);
  });
});

describe("resizeColumn", () => {
  it("sets a width", () => {
    expect(widthOf(resizeColumn(defaultLayout(), "bpm", 200), "bpm")).toBe(200);
  });

  it("clamps to something readable and something finite", () => {
    expect(widthOf(resizeColumn(defaultLayout(), "bpm", 1), "bpm")).toBe(MIN_COLUMN_WIDTH);
    expect(widthOf(resizeColumn(defaultLayout(), "bpm", 99_999), "bpm")).toBe(MAX_COLUMN_WIDTH);
    expect(widthOf(resizeColumn(defaultLayout(), "bpm", Number.NaN), "bpm")).toBe(MIN_COLUMN_WIDTH);
  });

  it("rounds to whole pixels", () => {
    expect(widthOf(resizeColumn(defaultLayout(), "bpm", 120.6), "bpm")).toBe(121);
  });

  it("leaves other columns alone", () => {
    const after = resizeColumn(defaultLayout(), "bpm", 200);
    expect(widthOf(after, "title")).toBe(specOf("title")?.width);
  });
});

describe("auto-size", () => {
  it("returns one column to its catalogue width", () => {
    const resized = resizeColumn(defaultLayout(), "bpm", 300);
    const after = autoSizeColumn(resized, "bpm");
    expect(widthOf(after, "bpm")).toBe(specOf("bpm")?.width);
  });

  it("returns every column", () => {
    let layout = defaultLayout();
    layout = resizeColumn(layout, "bpm", 300);
    layout = resizeColumn(layout, "title", 500);
    const after = autoSizeAll(layout);
    expect(after.widths).toEqual({});
    expect(widthOf(after, "title")).toBe(specOf("title")?.width);
  });

  it("is a no-op on a column that was never resized", () => {
    const start = defaultLayout();
    expect(autoSizeColumn(start, "bpm")).toBe(start);
  });
});

describe("resolve", () => {
  it("returns the visible columns in order, at their current widths", () => {
    const layout = resizeColumn(defaultLayout(), "bpm", 200);
    const columns = resolve(layout);
    // The fixed row number leads, then the layout's own order.
    expect(columns.map((c) => c.key)).toEqual([...FIXED, ...layout.order]);
    expect(columns.find((c) => c.key === "bpm")?.width).toBe(200);
  });

  it("restores Track Title even when a caller supplies a layout without it", () => {
    expect(resolve({ order: ["preview", "artwork", "bpm"], widths: {} }).map((column) => column.key))
      .toEqual(["trackNo", "preview", "artwork", "title", "bpm"]);
  });

  it("renders detail columns from a saved layout", () => {
    expect(resolve({ order: ["title", "size", "cloud", "artist"], widths: {} }).map((column) => column.key))
      .toEqual(["trackNo", "title", "size", "cloud", "artist"]);
  });
});

describe("sanitise", () => {
  it("accepts a good layout unchanged", () => {
    const layout = resizeColumn(defaultLayout(), "bpm", 200);
    expect(sanitise(layout)).toEqual(layout);
  });

  it("falls back when the stored value is nonsense", () => {
    // A broken layout must render a working table, not an empty one.
    for (const bad of [null, undefined, 7, "x", [], {}, { order: [] }]) {
      expect(sanitise(bad).order).toEqual(defaultLayout().order);
    }
  });

  it("drops columns that no longer exist", () => {
    const got = sanitise({ order: ["title", "wasRemoved", "bpm"], widths: {} });
    expect(got.order).toEqual(["title", "bpm"]);
  });

  it("drops a repeated column", () => {
    expect(sanitise({ order: ["title", "title", "bpm"], widths: {} }).order)
      .toEqual(["title", "bpm"]);
  });

  it("repairs a saved layout that hid Track Title", () => {
    expect(sanitise({ order: ["preview", "artwork", "bpm"], widths: {} }).order)
      .toEqual(["preview", "artwork", "title", "bpm"]);
  });

  it("preserves saved detail columns and their widths", () => {
    expect(sanitise({ order: ["title", "size", "artist", "cloud"], widths: { size: 100, artist: 250 } }))
      .toEqual({ order: ["title", "size", "artist", "cloud"], widths: { size: 100, artist: 250 } });
    expect(sanitise({ order: ["size", "cloud"], widths: {} }).order).toContain("size");
  });

  it("drops widths that are not usable numbers", () => {
    const got = sanitise({
      order: ["title"],
      widths: { title: 200, bpm: "wide", key: Number.NaN, gone: 100 },
    });
    expect(got.widths).toEqual({ title: 200 });
  });

  it("clamps a stored width that is out of range", () => {
    const got = sanitise({ order: ["title"], widths: { title: 99_999 } });
    expect(got.widths.title).toBe(MAX_COLUMN_WIDTH);
  });
});

describe("squeezeColumns", () => {
  const total = (layout: Layout, mode: "partial" | "full" = "partial") =>
    resolve(layout, mode).reduce((sum, column) => sum + column.width, 0);

  it("fits the row into the visible width, shrinking or growing", () => {
    const layout = defaultLayout();
    for (const available of [400, 3000]) {
      const squeezed = squeezeColumns(layout, resolve(layout), available);
      expect(total(squeezed)).toBeLessThanOrEqual(available);
      expect(total(squeezed)).toBeGreaterThan(available - resolve(layout).length);
    }
  });

  it("has no readable minimum, and a stored narrow width survives sanitise", () => {
    const layout = defaultLayout();
    const squeezed = squeezeColumns(layout, resolve(layout), 200);
    const narrowest = Math.min(...resolve(squeezed).map((column) => column.width));
    expect(narrowest).toBeLessThan(MIN_COLUMN_WIDTH);
    expect(sanitise(squeezed)).toEqual(squeezed);
  });

  it("keeps the fixed-width Artwork at its width", () => {
    const layout = defaultLayout();
    const squeezed = squeezeColumns(layout, resolve(layout), 500);
    expect(resolve(squeezed).find((column) => column.key === "artwork")?.width).toBe(80);
  });

  it("leaves the layout alone without a usable width", () => {
    const layout = defaultLayout();
    expect(squeezeColumns(layout, resolve(layout), 0)).toBe(layout);
    expect(squeezeColumns(layout, resolve(layout), Number.NaN)).toBe(layout);
  });
});

describe("the Explorer's layout", () => {
  it("is the FolderTracks header, in the capture's order and widths", () => {
    const columns = resolve(folderLayout()).map((c) => [c.key, c.width]);
    expect(columns).toEqual([
      ["trackNo", 47],
      ["preview", 200], ["artwork", 80], ["title", 128], ["artist", 128], ["album", 128],
      ["genre", 128], ["bpm", 80], ["rating", 90], ["duration", 80], ["key", 128],
      ["fileName", 128],
    ]);
  });

  it("names only real columns", () => {
    for (const key of FOLDER_VISIBLE) expect(specOf(key)).toBeDefined();
  });

  it("is what a broken stored layout falls back to when asked", () => {
    expect(sanitise(null, folderLayout).order).toEqual([...FOLDER_VISIBLE]);
    expect(sanitise({ order: [] }, folderLayout).widths.preview).toBe(200);
    // And not otherwise: the collection's table keeps its own default.
    expect(sanitise(null).order).toEqual(defaultLayout().order);
  });
});

describe("reorderTarget", () => {
  // #, Preview, Title, Key: 47, 128, 387 and 73 wide.
  const spans = [
    { left: 0, right: 47 },
    { left: 47, right: 175 },
    { left: 175, right: 562 },
    { left: 562, right: 635 },
  ];

  it("stays put until the floating heading passes a neighbour's middle", () => {
    expect(reorderTarget(spans, 3, 400, 473, 1)).toBe(3);
    expect(reorderTarget(spans, 3, 368, 441, 1)).toBe(2);
  });

  it("moves right once the floating heading's right edge passes the next middle", () => {
    expect(reorderTarget(spans, 1, 200, 328, 1)).toBe(1);
    expect(reorderTarget(spans, 1, 250, 378, 1)).toBe(2);
    expect(reorderTarget(spans, 1, 560, 688, 1)).toBe(3);
  });

  it("does not swap a narrow heading back and forth over a wide one", () => {
    // Key dragged left by a few pixels into Title's box: not past its middle.
    expect(reorderTarget(spans, 3, 540, 613, 1)).toBe(3);
  });

  it("never moves in front of the fixed columns", () => {
    expect(reorderTarget(spans, 1, -40, 88, 1)).toBe(1);
  });
});

describe("the whole artwork's layout (#575)", () => {
  // rekordbox 7.2.19 macOS, static: each table keeps a second layout under
  // its name with `-FullArtwork` appended, opened from a second default
  // table. Between every pair the Artwork column becomes id 61, Summary
  // (id 63) follows it, and the collection and playlist tables hide Track
  // Title, Artist, BPM and Key; the folder table keeps them.
  const full = fullArtworkLayout(defaultLayout(), true);

  it("opens with Summary after the Artwork and without the columns Summary shows", () => {
    expect(full.order).toEqual([
      "preview", "artwork", "summary", "duration", "rating", "comment", "label", "dateAdded", "releaseDate",
    ]);
    expect(resolve(full, "full").map((column) => column.key)).toEqual(["trackNo", ...full.order]);
    expect(specOf("summary")).toMatchObject({ label: "Summary", width: 128, sortable: false });
  });

  it("keeps the Explorer's columns, adding only Summary", () => {
    const folder = fullArtworkLayout(folderLayout(), false);
    expect(folder.order).toEqual(["preview", "artwork", "summary", ...FOLDER_VISIBLE.slice(2)]);
    // The upper part's Artwork width does not carry over.
    expect(folder.widths.artwork).toBeUndefined();
    expect(folder.widths.title).toBe(128);
  });

  it("puts the Artwork back when the layout it starts from had hidden it", () => {
    const base = toggleColumn(defaultLayout(), "artwork");
    expect(fullArtworkLayout(base, true).order.slice(0, 3)).toEqual(["preview", "artwork", "summary"]);
  });

  it("cannot hide the whole artwork's Artwork column, and can hide Track Title", () => {
    expect(requiredColumns("full")).toEqual(["artwork"]);
    expect(requiredColumns("partial")).toEqual(REQUIRED_COLUMNS);
    expect(toggleColumn(full, "artwork", "full")).toBe(full);
    const titled = toggleColumn(full, "title", "full");
    expect(titled.order).toContain("title");
    expect(toggleColumn(titled, "title", "full").order).not.toContain("title");
    // A whole-artwork layout missing its Artwork has it restored, not Title.
    const bare = { order: ["summary", "genre"] as ColumnKey[], widths: {} };
    expect(resolve(bare, "full").map((column) => column.key)).toEqual(["trackNo", "artwork", "summary", "genre"]);
    expect(sanitise(bare, defaultLayout, "full").order).toEqual(["artwork", "summary", "genre"]);
  });

  it("keeps Summary out of the upper part's table and menu", () => {
    expect(AVAILABLE_COLUMNS).not.toContain("summary");
    expect(resolve(full).map((column) => column.key)).not.toContain("summary");
    expect(toggleColumn(defaultLayout(), "summary")).toEqual(defaultLayout());
    expect(sanitise(full).order).not.toContain("summary");
    expect(menuColumns("partial")).toBe(MENU_COLUMNS);
  });

  it("lists Summary in the menu where the Artwork is, which the whole artwork's menu has not", () => {
    const keys = menuColumns("full").map((column) => column.key);
    const at = MENU_COLUMNS.findIndex((column) => column.key === "artwork");
    expect(keys[at]).toBe("summary");
    expect(keys).not.toContain("artwork");
    expect(keys).toHaveLength(MENU_COLUMNS.length);
  });
});

describe("the Artwork column's width (#575)", () => {
  // rekordbox 7.2.19 adds the upper part's Artwork (id 60) at 80 with a
  // minimum and maximum of 80 and without the resizable flag.
  it("stays 80 wide whatever a layout says, and its edge cannot be dragged", () => {
    const layout = defaultLayout();
    expect(resizeColumn(layout, "artwork", 140)).toBe(layout);
    const stored = { order: layout.order, widths: { artwork: 140 } };
    expect(widthOf(stored, "artwork")).toBe(80);
    expect(resolve(sanitise(stored)).find((column) => column.key === "artwork")?.width).toBe(80);
  });
});
