# Build-up sort

[Documentation](../README.md) · [User guide](../user/build-up-sort.md)

A click on the browser's Preview header sorts by how long each track builds
up before its first drop; a line on each row's preview marks that drop.
rekordbox does not sort its Preview column, so this order is RBXport's own.
The drop is defined as the point where the bass reaches full strength; an
intro with a lighter kick counts as build-up.

| Part | Where |
| --- | --- |
| Heuristic, `Buildup`, sort key | `crates/rbl-index/src/buildup.rs` |
| `SortColumn::Buildup`, ranks | `crates/rbl-index/src/view.rs`; Explorer folders in `folder.rs` |
| Overview reader, `buildup.json` store | `src-tauri/src/buildup.rs` |
| When it is read | `ensure_buildup`, `buildup_of` in `src-tauri/src/state.rs`; `open_view`, `enrich_drop_at` in `src-tauri/src/commands.rs` |
| Wire name `"preview"` | `sort_from_wire` in `src-tauri/src/state.rs` |
| First click descending | `nextSort` in `src/lib/viewSpec.ts` |
| The line | `src/views/browser/WaveformPreview.tsx`, `.previewDrop` in `TrackTable.module.css` |

## Input

- **Overview:** the low (bass) byte of each column of `PWV6` in the track's
  `.2EX`, the three-band overview with three bytes a column (low, mid,
  high; `waveform_layout("bands")`). rekordbox writes 1,200 columns; the
  code uses whatever count the section holds.
- **Length:** the library's `length_sec` for the track, whole seconds.
- **File:** the track's analysis `.DAT` (from the index, or registered since
  it was read), resolved against the share root, then its `.2EX` sibling. A
  path that leaves the share root is not analysed.

`read_bass` reads only the `PMAI` header, the 12-byte section frames and the
`PWV6` payload, seeking past the rest; the full-resolution `PWV7` in the same
file is 100 kB and more. A frame with `header < 12` or `header > len`, a
payload over 1 MiB, a payload cut short, or a file that is not an analysis
file gives an empty overview. Only a file that cannot be opened or read is
an error.

## The heuristic

`first_drop(low, duration) -> Option<usize>` returns the drop's column, or
`None` for no drop. It is a port of the reference definition the user chose
the heuristic with, in `f64` with the same operations in the same order, so
results are bit-identical. That definition is not in the repository; its 12
synthetic cases are the unit test `buildup::tests::the_twelve_reference_cases_hold`.

| Constant | Value | Meaning |
| --- | ---: | --- |
| `SMOOTH_S` | 2.0 | Seconds the bass level is averaged over. |
| `HOLD_S` | 8.0 | Seconds a level must be held to count. |
| `KEEP` | 0.8 | Share of the columns in that stretch that must hold it. |
| `FLOOR` | 14.0 | A reference level below this means no drop. |
| `START` | 0.5 | Share of the reference level where the bass begins. |
| `FULL` | 0.75 | Share of the reference level that is full strength. |
| `STEP` | 0.85 | The stretch before full strength must be below this share of the stretch after it, or there was no build-up. |

With `n` columns:

1. `n == 0` or `duration <= 0`: `None`.
2. `columns_for(s) = max(1, floor(s * n / duration + 0.5))`.
3. Envelope: with `w = columns_for(SMOOTH_S)`, `env[i]` is the mean of `low`
   over `[i - w/2, i - w/2 + w)` (integer division), clipped to the track.
4. `hold = columns_for(HOLD_S)`.
5. Reference level: the nearest-rank 90th percentile,
   `sorted(env)[ceil(0.9 * n) - 1]`. Below `FLOOR`: `None`.
6. `first_hold(level)`: the first `i` with `env[i] >= level` where at least
   `ceil(KEEP * hold - 1e-9)` of `env[i .. min(n, i + hold)]` are `>= level`.
   Columns past the end do not count.
7. `begin = first_hold(START * ref)`; none: `None`.
8. `top = first_hold(FULL * ref)`; none, or `top <= begin`: `begin`.
9. `before` = upper median of `env[begin..top]`, `after` = upper median of
   `env[top .. min(n, top + hold)]` (upper median: `sorted[len / 2]`).
   `top` if `before < STEP * after`, else `begin`.

A few of the cases, 1,200 columns each:

| Case | Length | Bass runs (columns × level) | Column | Build-up |
| --- | ---: | --- | ---: | ---: |
| Full strength from the first column | 360 s | 1200 × 40 | 0 | 0 s |
| Lighter intro kick, then full strength | 360 s | 200 × 24, 1000 × 40 | 199 | 59.7 s |
| Intro almost at full strength | 360 s | 200 × 36, 1000 × 40 | 0 | 0 s |
| Three minutes of build-up | 360 s | 600 × 5, 600 × 40 | 601 | 180.3 s |
| Bass only in the last five seconds | 360 s | 1183 × 0, 17 × 40 | none | no drop |

## Outcome and sort key

`Buildup::of(low, duration_sec)` gives one of:

| Outcome | When |
| --- | --- |
| `NotAnalysed` (default) | No usable overview: no analysis path, no `.2EX`, no `PWV6`, or an empty one. |
| `Drop { column, columns }` | `first_drop` found a column; `column < columns`. |
| `NoDrop` | A usable overview without a drop, including a track with length 0. |

`Library::buildup_key(row)` orders them ascending:

| Key | Rows |
| --- | --- |
| `(0, 0)` | Not analysed |
| `(1, seconds.to_bits())` | Drop, `seconds = column * length_sec / columns` as `f64`; never negative, so the bits order as the numbers do |
| `(2, 0)` | No drop |

`column_rank` sorts the library's rows by that key with a stable sort, so
ties keep row order, and gives every row a unique rank. Descending sorts by
the reversed rank: the exact reverse, ties included. `Buildup` is not in
`SortColumn::ALL`; its rank lives in its own `OnceLock` (`buildup_rank`),
as for `FileCreated`. Until the outcomes are read, `rank_of` returns `None`
and a sort by it leaves the view's own order.

The frontend sends `"preview"`. Its first click is descending (no drop,
longest build-up first, not analysed last), the second ascending, the third
no sort; every other column starts ascending.

- **Explorer folder:** library tracks use `buildup_key`; loose files sort
  as `(0, 0)`, not analysed.
- **Device:** `DeviceView` has no key for the column, so ascending keeps the
  list order and descending reverses it.

## When it is read

| Trigger | What happens |
| --- | --- |
| `open_view` sorted by `"preview"` | `open_view_scoped` calls `ensure_buildup` before the index sorts. For a folder, `commands::open_view` calls it on a blocking thread before `explorer::open_folder`. |
| `ensure_buildup(snapshot)` | Once per library snapshot: `Library::buildup_or_read` asks the store for every row, through `file_time::read_rows` (one thread below 2,048 rows, else up to 8 workers). Then `Store::save`. Nothing for a retired snapshot. |
| `fetch_rows` with `"preview"` in `extraColumns` | `enrich_drop_at` → `buildup_of`: the snapshot's outcomes when a sort has read them, else each row of the page through the store. A page never reads the whole library. |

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
`dirs::data_dir()/rbxport/`.

```json
{"version":1,"entries":{"/path/to/share/PIONEER/USBANLZ/P016/0000A1B2/ANLZ0000.2EX":
  {"modified":1766000000000000000,"size":182345,"duration":360,
   "outcome":{"drop":{"column":601,"columns":1200}}}}}
```

`outcome` is `"notAnalysed"`, `"noDrop"` or `{"drop":{"column":n,"columns":n}}`.

- **Key:** the absolute path of the `.2EX` (`to_string_lossy`).
- **An entry holds** while the file's mtime (nanoseconds since the Unix
  epoch), its size and the track's `length_sec` equal what it was read with,
  and `column < columns`. Otherwise the file is read again and the entry
  replaced.
- **Not kept:** a `.2EX` that does not exist or cannot be read gives
  `NotAnalysed` and no entry. A readable `.2EX` without an overview is kept
  as `notAnalysed`, so it is not opened on every sort.
- **Loading:** on first use. Missing, unreadable, damaged or another
  `version`: read as empty, logged (except missing), never an error.
- **Saving:** `Store::save`, after a whole-library pass, only when something
  changed. `crate::durable::write` replaces the file whole. A failed write
  is logged and retried on the next save.
- **`VERSION`:** a constant in `src-tauri/src/buildup.rs`, now 1. Raise it
  by hand whenever `first_drop`, one of its constants or the file format
  changes, or outcomes kept from before outlive the change.

Files are read with the store's mutex released.

## On the wire

`row.extra.dropAt` is set whenever `fetch_rows` is asked for `"preview"`:

| Value | Rows |
| --- | --- |
| `column / columns`, a number in `[0, 1)` | A library track with a drop |
| `null` | No drop, not analysed, a loose Explorer file, a device row |

It comes from the same outcome as the sort. The page draws the line only
when `dropAt` is a number and the row is analysed, at
`min(round(dropAt * width), width - 1)` px, as a DOM element over the canvas
(so a new value does not repaint the bitmap). A new value reaches the page
only when rows are fetched again.

## Known limits

- **Bass byte only:** a sub-bass, bass line or rumble counts as a kick. No
  beats, phrases or breakdowns; the first full-strength stretch is the drop,
  not the biggest one.
- **End of track:** at least 80% of a hold must fit before the end, so a
  drop in the last 6.4 seconds or so is not found.
- **Resolution:** one column is `length / 1200` (0.3 s for a 6-minute track,
  3 s for an hour-long mix) and the envelope is smoothed over 2 s.
- **Absolute floor:** `FLOOR` is in raw `PWV6` byte units.
- **Accuracy:** the tests use synthetic overviews; the repository holds no
  measurement on real tracks.
- **Page reads are not saved** until the next whole-library pass; a session
  closed before one reads those files again.
- **No pruning:** entries for `.2EX` paths that no longer exist stay in the
  file (about 200 bytes each).
- **Explorer:** the first folder sort by Preview reads the whole library.
- **No progress feedback** for the first sort.
