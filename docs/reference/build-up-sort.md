# Build-up sort

[Documentation](../README.md) · [User guide](../user/build-up-sort.md)

A click on the browser's Preview header sorts by how long each track builds
up before its first drop. rekordbox does not sort its Preview column, so this
order is RBXport's own. The drop is defined as the point where the RGB
overview turns thick and red; a thin or green intro, even with a kick, counts
as build-up. Nothing is drawn on the row's waveform.

| Part | Where |
| --- | --- |
| Heuristic, `Buildup`, sort key | `crates/rbl-index/src/buildup.rs` |
| `SortColumn::Buildup`, ranks | `crates/rbl-index/src/view.rs`; Explorer folders in `folder.rs` |
| Overview reader, `buildup.json` store | `src-tauri/src/buildup.rs` |
| When it is read | `ensure_buildup` in `src-tauri/src/state.rs`; `open_view` in `src-tauri/src/commands.rs` |
| Wire name `"preview"` | `sort_from_wire` in `src-tauri/src/state.rs` |
| First click descending | `nextSort` in `src/lib/viewSpec.ts` |

## Input

- **Overview:** `PWV4` in the track's `.EXT`, the colour overview with six
  bytes a column (`waveform_layout("colour")`): byte 0 the height out of
  127, bytes 3, 4 and 5 red, green and blue, which track the low, mid and
  high bands. Bytes 1 and 2 are not used. rekordbox writes 1,200 columns;
  the code uses whatever count the section holds.
- **Length:** the library's `length_sec` for the track, whole seconds.
- **File:** the track's analysis `.DAT` (from the index, or registered since
  it was read), resolved against the share root, then its `.EXT` sibling. A
  path that leaves the share root is not analysed.

The reader reads only the `PMAI` header, the 12-byte section frames and the
`PWV4` payload, seeking past the rest; the `PWV5` detail in the same file is
far larger. A frame with `header < 12` or `header > len`, a payload over
1 MiB, a payload cut short, or a file that is not an analysis file gives an
empty overview. Only a file that cannot be opened or read is an error.

## The heuristic

It is a port of a reference definition the user chose the heuristic with;
that definition is not in the repository. Its seven synthetic cases are unit
tests in `crates/rbl-index/src/buildup.rs`.

| Constant | Value | Meaning |
| --- | ---: | --- |
| `SMOOTH_S` | 4.0 | Seconds the energy is averaged over. |
| `HOLD_S` | 4.0 | Seconds the drop level must be held. |
| `PCT` | 90 | Percentile of the envelope that is the reference level. |
| `DROP_SHARE` | 0.80 | Share of the reference level that is the drop level. |
| `NO_DROP` | 0.20 | A reference level below this means no drop. |

With `cols` columns and `cps = cols / length_sec`:

1. `cols == 0` or `length_sec <= 0`: not analysed.
2. Energy: `e[i] = height[i] / 127 * r / (r + g + b)`, with the red share 0
   when `r + g + b == 0`.
3. Envelope: with `n = max(1, floor(SMOOTH_S * cps))`, `env[i]` is the sum
   of `e` over `[i - n/2, i - n/2 + n)` (integer division), clipped to the
   track, divided by `n`. Columns past either end count as zero, so the
   envelope is lower in the first and last two seconds.
4. Reference level `ref`: the 90th percentile of `env`, interpolated
   linearly between the two nearest ranks. `ref < NO_DROP`: no drop, with
   `calm = ref`.
5. `hold = max(1, floor(HOLD_S * cps))`, `level = DROP_SHARE * ref`. The drop
   column is the first column of the first run of `hold` consecutive columns
   with `env >= level`; with no run that long, the first column with
   `env >= level`.
6. `drop seconds = column / cps`. `before` = mean `height / 127` of the
   columns before the drop, 0 for a drop at column 0.

The seven cases, 1,200 columns over 300 s, so one column is 0.25 s:

| Case | Columns × height × colour | Drop |
| --- | --- | ---: |
| Hard kick from the start | 1200 × 120 × red | 1.25 s |
| Thin green | 1200 × 40 × green | none |
| Thick green | 1200 × 120 × green | none |
| Silence | 1200 × 0 × black | none |
| Step near 60 s | 240 × 30 × blue, 960 × 120 × red | 61.25 s |
| Step near 100 s | 400 × 40 × green, 800 × 120 × red | 101.25 s |
| Step near 150 s | 600 × 60 × orange, 600 × 125 × red | 151.0 s |

The tests allow the steps 3 s either way and the hard kick anything below
2 s, and check the order: silence, thin green, thick green, then the steps
at 150, 100 and 60 s, then the hard kick.

## Outcome and sort key

| Outcome | When |
| --- | --- |
| Not analysed (default) | No usable overview: no analysis path, no `.EXT`, no `PWV4`, or an empty one, or a length of 0. |
| Drop | The heuristic found a column; kept with its seconds and `before`. |
| No drop | `ref < NO_DROP`; kept with `calm`. |

`Library::buildup_key(row)` orders them ascending:

| Rows | Key |
| --- | --- |
| Not analysed | lowest group |
| Drop | middle group, by drop seconds rounded to whole seconds, then by `before`, highest first |
| No drop | highest group, by `calm`, highest first |

`column_rank` sorts the library's rows by that key with a stable sort, so
ties keep row order, and gives every row a unique rank. Descending sorts by
the reversed rank: the exact reverse, ties included. `Buildup` is not in
`SortColumn::ALL`; its rank lives in its own `OnceLock` (`buildup_rank`),
as for `FileCreated`. Until the outcomes are read, `rank_of` returns `None`
and a sort by it leaves the view's own order.

The frontend sends `"preview"`. Its first click is descending, which shows:
no drop with the calmest first, then the longest build-up first, equal whole
seconds with the thinnest build-up (lowest `before`) first, not analysed
last. The second click is ascending, the third no sort; every other column
starts ascending. The header's tooltip states the rule in short.

- **Explorer folder:** library tracks use `buildup_key`; loose files sort
  as not analysed.
- **Device:** `DeviceView` has no key for the column, so ascending keeps the
  list order and descending reverses it.

## When it is read

| Trigger | What happens |
| --- | --- |
| `open_view` sorted by `"preview"` | `open_view_scoped` calls `ensure_buildup` before the index sorts. For a folder, `commands::open_view` calls it on a blocking thread before `explorer::open_folder`. |
| `ensure_buildup(snapshot)` | Once per library snapshot: `Library::buildup_or_read` asks the store for every row, through `file_time::read_rows` (one thread below 2,048 rows, else up to 8 workers). Then `Store::save`. Nothing for a retired snapshot. |

Fetching rows reads nothing for this column: rows carry no build-up data.

The outcomes live in a `OnceLock` on `Library`. `Library::clone` carries
them; a reload (`rbl_index::load`) starts without them. A track analysed in
RBXport mid-session therefore keeps its old outcome in a sorted snapshot
until the reload the analysis queue asks for when it drains. The first sort
ever blocks `open_view` until every overview is read; there is no progress
event.

`overview_owner` copies the registered-analysis map and the share root
under `fresh_analysis` then `inner`, and releases both before any file is
touched, keeping the lock-order rules in `state.rs`.

## `buildup.json`

`buildup::default_path()` puts it beside `last-played.jsonl`: the
`RBXPORT_STATE_DIR` folder when that is set (test runs), else
`dirs::data_dir()/rbxport/`. It holds `{"version":n,"entries":{...}}`.

- **Key:** the absolute path of the `.EXT` (`to_string_lossy`).
- **An entry holds** while the file's mtime (nanoseconds since the Unix
  epoch), its size and the track's `length_sec` equal what it was read with.
  Otherwise the file is read again and the entry replaced.
- **Not kept:** an `.EXT` that does not exist or cannot be read gives not
  analysed and no entry. A readable `.EXT` without an overview is kept as
  not analysed, so it is not opened on every sort.
- **Loading:** on first use. Missing, unreadable, damaged or another
  `version`: read as empty, logged (except missing), never an error.
- **Saving:** `Store::save`, after a whole-library pass, only when something
  changed. `crate::durable::write` replaces the file whole. A failed write
  is logged and retried on the next save.
- **`VERSION`:** a constant in `src-tauri/src/buildup.rs`. It was raised for
  this rule, so a store written by the earlier bass-only rule (`PWV6` in the
  `.2EX`) is read as empty and every track is read again on the first sort.
  Raise it by hand whenever the heuristic, one of its constants or the file
  format changes, or outcomes kept from before outlive the change.

Files are read with the store's mutex released.

## Known limits

- **Red is the low band, not a kick:** a sub-bass, bass line or rumble
  counts as much. No beats, phrases or breakdowns; the first stretch at the
  drop level is the drop, not the biggest one.
- **Fallback:** a track whose reference level reaches `NO_DROP` always gets
  a drop. Without a 4 s run at the drop level, the first column at that
  level counts, however short the moment.
- **Colour only:** a thick track that stays green or blue has no drop.
- **Edges:** zero padding halves the envelope at the start, so a track at
  full strength from the first column has its drop at about 1 s, not 0.
- **Resolution:** one column is `length / 1200` (0.3 s for a 6-minute track,
  3 s for an hour-long mix) and the envelope is smoothed over 4 s.
- **Accuracy:** the tests use synthetic overviews; the repository holds no
  measurement on real tracks.
- **No pruning:** entries for `.EXT` paths that no longer exist stay in the
  file.
- **Explorer:** the first folder sort by Preview reads the whole library.
- **No progress feedback** for the first sort.
