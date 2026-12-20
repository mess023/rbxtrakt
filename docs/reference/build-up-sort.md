# Build-up sort

[Documentation](../README.md) · [User guide](../user/build-up-sort.md)

A click on the browser's Preview header sorts by how much of each track
builds up before the beat starts. rekordbox does not sort its Preview
column, so this order is RBXport's own. The drop is defined as the start of
the continuous beat: the first stretch of about eight seconds in which the
RGB detail waveform repeats on the track's beat grid while the RGB overview
is at least half as loud as the track's loud part. A track without such a
stretch has no drop and is build-up from start to end. Analyses without a
usable detail waveform, and tracks without a BPM, fall back to the earlier
overview-only rule. Nothing is drawn on the row's waveform.

| Part | Where |
| --- | --- |
| Rule (beat start and overview fallback), `Buildup`, sort key | `crates/rbl-index/src/buildup.rs` |
| `SortColumn::Buildup`, ranks | `crates/rbl-index/src/view.rs`; Explorer folders in `folder.rs` |
| Waveform reader (`PWV4` and `PWV5`), `buildup.json` store | `src-tauri/src/buildup.rs` |
| When it is read | `ensure_buildup` in `src-tauri/src/state.rs`; `open_view` in `src-tauri/src/commands.rs` |
| Wire name `"preview"` | `sort_from_wire` in `src-tauri/src/state.rs` |
| First click descending | `nextSort` in `src/lib/viewSpec.ts` |

## Input

- **Overview:** `PWV4` in the track's `.EXT`, the colour overview with six
  bytes a column (`waveform_layout("colour")`): byte 0 the height out of
  127, bytes 3, 4 and 5 red, green and blue, which track the low, mid and
  high bands. Bytes 1 and 2 are not used. rekordbox writes 1,200 columns;
  the code uses whatever count the section holds.
- **Detail:** `PWV5` in the same `.EXT`, the colour detail with two bytes an
  entry, a big-endian `u16`: red in bits 15 to 13, green in 12 to 10, blue
  in 9 to 7 (0 to 7 each), the height in bits 6 to 2 (0 to 31). There are
  150 entries a second, so the detail covers `entries / 150` seconds. An odd
  trailing byte is ignored.
- **Length:** the library's `length_sec` for the track, whole seconds.
- **Tempo:** the library's `bpm_x100 / 100`, the BPM rekordbox analysed. 0
  means no tempo.
- **File:** the track's analysis `.DAT` (from the index, or registered since
  it was read), resolved against the share root, then its `.EXT` sibling. A
  path that leaves the share root is not analysed.

The reader walks the section frames once: it reads the `PMAI` header, the
12-byte section frames and the `PWV4` and `PWV5` payloads, seeking past the
rest, and stops once it has both. Only the first section of each tag
counts. A frame that names impossible lengths (`header < 12` or
`header > len`), or a file cut short inside a frame, ends the walk;
sections read before it are kept. A file that is not an analysis file
gives no overview and no detail. A `PWV4` payload over 1 MiB or cut short
gives an empty overview; a `PWV5` payload over 8 MiB (over seven hours)
or cut short counts as absent, so the overview rule applies. Only a file
that cannot be opened or read is an error.

## The rule

It is a port of the reference definitions the user chose the rule with:
the beat start (version 4 of the store), calibrated by ear so that it
agrees with the user's judgement on 40 of 45 tracks, and the overview rule
before it. Neither definition is in the repository. The calculations run in
`f64`; the beat score may differ from the reference in its last bits, but
the decisions at the thresholds agree on the test cases.

With `cols` overview columns, `n` detail entries and `detail_s = n / 150`:

1. `cols == 0` or `length_sec <= 0`: not analysed, whatever the detail.
2. `n < 1` (fewer than two bytes), a BPM of 0 or not a number, or no lag
   that fits (step 3 of the beat score): the
   [overview rule](#overview-rule-fallback).
3. Otherwise the [beat start](#beat-start).

### Overview level

Both rules measure loudness on the overview. With `cps = cols / length_sec`:

1. Energy: `e[i] = height[i] / 127 * r / (r + g + b)`, with the red share 0
   when `r + g + b == 0`.
2. Envelope: with `w = max(1, floor(4.0 * cps))` (four seconds), `env[i]` is
   the sum of `e` over `[i - w/2, i - w/2 + w)` (integer division), clipped
   to the track, divided by `w`. Columns past either end count as zero, so
   the envelope is lower in the first and last two seconds.
3. Reference level `ref`: the 90th percentile of `env`, interpolated
   linearly between the two nearest ranks.

### Beat start

| Quantity | Value | Meaning |
| --- | ---: | --- |
| Rate | 150 | Detail entries a second. |
| High-pass | 0.5 s (75 entries) | Moving mean removed before correlating. |
| Window | 4 s (600 entries) | Span of one beat score. |
| Hop | 0.5 s (75 entries) | Step between windows. |
| Lags | 1, 2 and 4 beats | Distances the pattern is compared over. |
| Beat score | 0.45 | Lowest score that counts as a beat. |
| Loud | 0.5 | Share of `ref` a window's overview level must reach. |
| Hold | 8 s (16 windows) | Stretch the beat must hold. |
| Keep | 13 of 16 | Windows of the stretch that must pass (0.8 × 16, rounded up). |

The beat score:

1. Signal: `x[i] = height[i] * red[i]` from the detail.
2. High-pass: subtract the centred 75-entry moving mean, the sum over
   `[i - 37, i + 37]` with entries past either end as zero, always divided
   by 75 (numpy's `convolve(x, ones(75) / 75, "same")`).
3. Lags: `L = 150 * 60 / (bpm * f)` entries for `f` in 1, 0.5 and 0.25,
   that is one, two and four beats. A lag with `L < 4` or `2L > 600` is
   skipped: one beat fits from 30 to 2,250 BPM, two beats from 60 to 4,500
   and four beats from 120 to 9,000. With no lag left the overview rule
   applies.
4. Windows: window `j` starts at `s = 75j` for every `s < max(1, n - 600)`
   and covers `[s, min(s + 600, n))`.
5. Score of a lag in a window: `(Σ x[t]·x[t+L] − Σ x[t]·x[t+L/2]) /
   (Σ x[t]² + 1e-9)` over the window. `x[t+L]` is interpolated linearly for
   a fractional lag and is 0 where `t + floor(L) + 1 >= n`. The subtracted
   term keeps a pattern that repeats every `L` but not every `L/2`: a pulse
   on the beat, not a constant tone or a pulse twice as fast.
6. `score[j]` is the highest score over the lags that fit.

The decision:

1. Loud: `ref > 0` and `env[c] >= 0.5 * ref`, at the overview column
   `c = min(cols - 1, floor(j * 0.5 / detail_s * cols))` of the window's
   start.
2. A window passes when `score[j] >= 0.45` and it is loud.
3. The drop is the first window `j` that passes and of which at least 13 of
   the 16 windows `[j, j + 16)` pass.
4. `fraction = min(0.999, j * 0.5 / detail_s)`, `percent = 100 * fraction`.
   `before` = mean `height / 127` of the overview columns before
   `floor(fraction * cols)`, 0 when there are none.
5. No such window: no drop, with `calm = ref`.

The share comes from the detail's own length; `length_sec` only sets the
overview's four-second window.

The unit tests in `crates/rbl-index/src/buildup.rs` build a synthetic
overview and detail for each case, with the expected values computed by the
reference definition:

- a beat from the start: a drop at 0 %;
- 60 beatless seconds, then a beat at 128 BPM: a drop at 56.5 s, the
  first window that holds kicks;
- a beat everywhere, quiet at first and then loud: a drop where it turns
  loud;
- no beat at all (noise, or a constant level): no drop;
- no detail, less than one entry, a BPM of 0, 20, 9,001 or not a number:
  the overview rule's outcome;
- no overview, or no length: not analysed, with a detail or without.

A kick on one beat in four at 115 BPM is a known limit, not a test that
must find it.

### Overview rule (fallback)

The rule before the beat start, unchanged, for analyses without a usable
detail.

| Constant | Value | Meaning |
| --- | ---: | --- |
| `SMOOTH_S` | 4.0 | Seconds the energy is averaged over. |
| `HOLD_S` | 4.0 | Seconds the drop level must be held. |
| `PCT` | 90 | Percentile of the envelope that is the reference level. |
| `DROP_SHARE` | 0.80 | Share of the reference level that is the drop level. |
| `NO_DROP` | 0.20 | A reference level below this means no drop. |

1. `ref < NO_DROP`: no drop, with `calm = ref`.
2. `hold = max(1, floor(HOLD_S * cps))`, `level = DROP_SHARE * ref`. The drop
   column is the first column of the first run of `hold` consecutive columns
   with `env >= level`; with no run that long, the first column with
   `env >= level`.
3. `percent = column * 100 / cols`. `before` = mean `height / 127` of the
   columns before the drop, 0 for a drop at column 0.

Its seven cases, 1,200 columns over 300 s, so one column is 0.25 s and 3 s
are 1 %:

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
| Drop | The beat start, or the overview rule, found a place; kept with its `percent` and `before`. |
| No drop | No stretch with a beat that holds, or under the overview rule `ref < NO_DROP`; kept with `calm = ref`. |

`Library::buildup_key(row)` orders them ascending:

| Rows | Key |
| --- | --- |
| Not analysed | lowest group |
| Drop | middle group, by `percent` rounded to a whole percent (half to even), then by `before`, highest first |
| No drop | highest group, by `calm`, highest first |

`column_rank` sorts the library's rows by that key with a stable sort, so
ties keep row order, and gives every row a unique rank. Descending sorts by
the reversed rank: the exact reverse, ties included. `Buildup` is not in
`SortColumn::ALL`; its rank lives in its own `OnceLock` (`buildup_rank`),
as for `FileCreated`. Until the outcomes are read, `rank_of` returns `None`
and a sort by it leaves the view's own order.

The frontend sends `"preview"`. Its first click is descending, which shows:
no drop with the calmest first, then the longest build-up first, equal whole
percents with the thinnest build-up (lowest `before`) first, not analysed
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
ever blocks `open_view` until every track's waveforms are read; there is no
progress event.

`overview_owner` copies the registered-analysis map and the share root
under `fresh_analysis` then `inner`, and releases both before any file is
touched, keeping the lock-order rules in `state.rs`.

## `buildup.json`

`buildup::default_path()` puts it beside `last-played.jsonl`: the
`RBXPORT_STATE_DIR` folder when that is set (test runs), else
`dirs::data_dir()/rbxport/`. It holds `{"version":n,"entries":{...}}`.

- **Key:** the absolute path of the `.EXT` (`to_string_lossy`).
- **An entry holds** while the file's mtime (nanoseconds since the Unix
  epoch), its size, the track's `length_sec` and its BPM equal what it was
  read with. Otherwise the file is read again and the entry replaced.
- **Not kept:** an `.EXT` that does not exist or cannot be read gives not
  analysed and no entry. A readable `.EXT` without an overview is kept as
  not analysed, so it is not opened on every sort.
- **Loading:** on first use. Missing, unreadable, damaged or another
  `version`: read as empty, logged (except missing), never an error.
- **Saving:** `Store::save`, after a whole-library pass, only when something
  changed. `crate::durable::write` replaces the file whole. A failed write
  is logged and retried on the next save.
- **`VERSION`:** a constant in `src-tauri/src/buildup.rs`, now 4: version 1
  was the bass of the three-band overview (`PWV6` in the `.2EX`), 2 the
  build-up in seconds, 3 the overview-only share, 4 the beat start. A store
  with another version is read as empty, so after the update every track is
  read again on the first sort; no track needs a new analysis. Raise it by
  hand whenever the rule, one of its constants or the file format changes,
  or outcomes kept from before outlive the change.

Files are read with the store's mutex released.

## Manual drop override

The user can correct a track's outcome by hand in the Show information
panel; see the [user guide](../user/build-up-sort.md#correct-a-drop-by-hand).
The correction is stored in RBXport's own file and read by the Preview sort
before the computed outcome. The rekordbox database is never written.

| Part | Where |
| --- | --- |
| Store, file format, the three commands, `TrackDropDto` | `src-tauri/src/drop_override.rs` |
| `DropOverride` (`NoDrop` or `At { tenths }`), `Library::set_drop_overrides`, the override step of `buildup_key` | `crates/rbl-index` |
| Applying the stored overrides | `AppState::publish_library` in `src-tauri/src/state.rs`, right after the Last played log |
| Panel | `src/views/info/DropOverride.tsx`, mounted from `src/views/info/InfoPanel.tsx`; time format and parser in `src/lib/dropTime.ts` |

### `drop-overrides.json`

- **Location:** beside `buildup.json` and `last-played.jsonl`, so the same
  folder rule applies: the `RBXPORT_STATE_DIR` folder when that is set (test
  runs), else `dirs::data_dir()/rbxport/`.
- **Shape:** `{"version":1,"byDb":{...},"byPath":{...}}`. Both maps hold, per
  library, an object from track id to value.
- **Key:** the same scheme as the Last played log. A library with a `DBID`
  is filed under `byDb["<DBID>"]`; a library without one is filed under
  `byPath["<master.db path>"]`. Inside, the track id is the library
  `ContentID` as a string. No new identity scheme.
- **Value:** `{"hasDrop":false}` for no drop, or `{"hasDrop":true,
  "tenths":n}` for a drop at `n` tenths of a second (an integer, `0` to the
  track's length in tenths). `tenths` is absent when `hasDrop` is false.
  A track without an entry has no override.
- **Version:** its own `VERSION`, now 1, separate from `buildup.json`'s.
- **Writing:** `crate::durable::write` replaces the whole file atomically. A
  write that fails is not an error: the change holds until the app closes
  and the command returns `saved: false`.
- **Reading:** a missing file reads as "no overrides". It is never an
  error. Inside a good file, an entry that cannot be trusted (a track id
  that is not a number, a drop without a time, a malformed value) is
  skipped and the rest is kept; a time stored with "no drop" is ignored.
- **Damaged or foreign version:** the file reads as "no overrides". Before
  the next write replaces it, it is copied once to `drop-overrides.json.bak`
  beside it; an existing `.bak` is never overwritten.
- **Unreadable** (the file exists but cannot be read, for example a lock or
  a permission error): it is never written over. A change is held in memory
  and reported with `saved: false`, and the file is read again on the next
  use. `Store::save_pending` retries a write that failed.

### Sort key with an override

An override is resolved before the computed outcome in `buildup_key`. The
computed outcomes themselves stay as they are: `Library::buildup()` still
returns them.

| Override | Sorts as |
| --- | --- |
| `NoDrop` | `NoDrop { calm }` with the computed `calm`, or 0 when the track has no computed no-drop outcome |
| `At { tenths }` | `Drop { percent, before }` with `percent = tenths / (length_sec * 10) * 100`, capped at 99.9, and the computed `before`, or 0 when there is none |
| None | The computed outcome, as above |

A track with a `length_sec` of 0 ignores its override. A track that is not
analysed ranks by its override, like any other. `set_drop_overrides` stores
the overrides by row and resets only `buildup_rank`, so changing or
removing an override re-sorts the column without reading any analysis file.

### IPC commands

Three Tauri commands. DTO fields are `camelCase`; the JS argument keys are
`camelCase` too and map to the snake_case Rust parameters. `track` is the
display id string `track_details` takes (the library `ContentID` as a
string). `tenths` is an integer: `Option<i64>` in Rust, a JSON number or
null. Errors are the existing `AppError` JSON `{ kind, message, detail? }`;
`kind` is camelCase on the wire (`notFound`, `malformed`, `internal`, and
so on), so the table below spells it that way.

| Command | Arguments | Returns |
| --- | --- | --- |
| `track_drop` | `track: string` | `TrackDrop` |
| `set_track_drop` | `track: string`, `hasDrop: boolean`, `tenths: number \| null` | `TrackDrop` |
| `reset_track_drop` | `track: string` | `TrackDrop` |

`TrackDrop`:

| Field | Type | Meaning |
| --- | --- | --- |
| `supported` | `boolean` | `false`: the panel shows its elements disabled. |
| `reason` | `"looseFile" \| "notInLibrary" \| "noLength" \| null` | Set only when `supported` is false. |
| `lengthTenths` | `number` | Track length in tenths of a second (`length_sec * 10`); 0 when unsupported. The upper bound of a valid time. |
| `auto` | `DropAuto` | What the rule made of the track. |
| `override` | `DropOverride \| null` | The user's correction, or null. |
| `saved` | `boolean` | `false` when the file could not be read or written, or a change waits to be written. |
| `generation` | `number` | The library generation after the call; unchanged by `track_drop`. |

`DropAuto` is tagged by `outcome`: `{"outcome":"notAnalysed"}`,
`{"outcome":"noDrop"}` or `{"outcome":"drop","tenths":n}`, where `n =
round(percent / 100 * lengthTenths)`. The library keeps the length in whole
seconds, so `lengthTenths` is always a multiple of 10, and `n` never
exceeds it; `track_drop` also clamps a stored time that is beyond the
length to `lengthTenths` in what it shows. `track_drop` returns `saved` from `Store::is_saved()`: `true` when the file was read and nothing waits to be written, so a correction held after a failed write or an unreadable file still shows `false` when the panel reads again. `DropOverride` is
`{"hasDrop":false}` or `{"hasDrop":true,"tenths":n}`.

Rules and errors:

| Case | Result |
| --- | --- |
| `set_track_drop` with `hasDrop` true and `tenths` null | `malformed`: "A drop time is needed when the track has a drop." |
| `set_track_drop` with `hasDrop` false and `tenths` set | `malformed`: "No time is stored when the track has no drop." |
| `tenths` below 0 | `malformed`: "The drop time is before the start of the track." |
| `tenths` greater than `lengthTenths` | `malformed`: "The drop time is beyond the end of the track." |
| `set` or `reset` for a loose file (id starts with `file:`) | `malformed`: "Drops can only be corrected for tracks in the collection." |
| `set` or `reset` for a track with no length | `malformed`: "This track has no length, so a drop time cannot be set." |
| `set` or `reset` for an id that is not in the collection | `notFound`: "Drops can only be corrected for tracks in the collection." |
| Any command before the library has loaded | `notFound`: "The library has not finished loading yet." |
| Any other failure | `internal`. |
| `track_drop` for an unsupported track | Not an error: `supported: false` with a `reason`. |
| Library opened read-only (rekordbox running) | Not an error: overrides live in RBXport's file. |

`auto` comes from one track read through the `buildup.json` store, not from
a whole-library read. Device tracks cannot be told from collection tracks
by id, so the frontend does not call the commands for them and shows the
panel disabled.

`set_track_drop` and `reset_track_drop` write the file, copy the library
snapshot, apply the overrides, rebuild only the Preview rank and publish it
with `replace_library`, which bumps the generation and clears the open
views (the path `record_deck_play` takes). The command emits
`library:changed` with the new generation and returns it. A `reset_track_drop`
for a track without an override does nothing: no publish, no event, the
current generation comes back. The panel calls `track_drop` again when the
library generation changes.

## Known limits

- **Red is the low band, not a kick:** anything low that repeats on the
  beat grid counts, such as a bass line pulsing with the beat. A groove
  without low end (hi-hats, claps, mids) gives no signal and no beat.
- **Sparse kick at a slow tempo:** the four-beat lag only fits at 120 BPM
  and above (`2L <= 600`). Below that a kick on one beat in four may not be
  found; a synthetic one at 115 BPM is not.
- **rekordbox's BPM:** the rule was calibrated with tempos from another
  analyser; the app uses rekordbox's. A half-tempo BPM shifts the lags to
  two, four and eight real beats (eight is skipped below 240 real BPM), and
  every lag's half is then a whole number of beats as well, so a kick on
  every beat scores close to 0. On a synthetic track at 128 BPM read as 64
  the beat is not found and the track has no drop.
- **Hold:** a beat must pass 13 of 16 windows from its first one; a beat
  that stops within the eight seconds does not count, and nothing after the
  first stretch that holds is looked at.
- **Resolution:** a window spans 4 s and starts every 0.5 s. The start
  usually comes out up to 3.5 s before the first kick, since a window that
  holds only its last half second of beat can already pass (the test with
  a beat at 60 s finds 56.5 s). The loud test uses one overview column,
  `length / 1200` (0.3 s for a 6-minute track, 3 s for an hour-long mix),
  smoothed over 4 s.
- **Overview rule:** red is the low band, not a kick; a track whose
  reference level reaches `NO_DROP` always gets a drop, and without a 4 s
  run at the drop level the first column at that level counts; a thick
  track that stays green or blue has no drop; zero padding puts the drop of
  a track at full strength from the first column at about 1 s, not 0.
- **Accuracy:** the calibration on real tracks (40 of 45 agreeing with the
  user) is not in the repository; the tests use synthetic waveforms.
- **No pruning:** entries for `.EXT` paths that no longer exist stay in the
  file.
- **Explorer:** the first folder sort by Preview reads the whole library.
- **No progress feedback** for the first sort.
