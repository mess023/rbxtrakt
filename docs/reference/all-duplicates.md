# All Duplicates

[Documentation](../README.md) · [User guide](../user/all-duplicates.md)

File › All Duplicates… lists every group of tracks that share a title and
an artist and are less than three seconds apart in length, the best copy of
each group first. `select all lowest quality` ticks every track but the
first of each group; `DELETE SELECTED PERMANENTLY` removes the ticked
tracks from the collection and deletes their files for good, after the copy
that stays has taken over their playlists and cues. The list is
made from the library index and one look at each listed file for its
size: no audio is decoded and nothing is written. It replaces the
Duplicated File Manager of the original project, whose menu item and screen
this fork does not have. The backend commands of that screen
(`find_duplicates`, `merge_duplicates`) are still there; nothing in the
interface calls them.

| Part | Where |
| --- | --- |
| Detection, quality order, exact copies, `all_duplicates`, `duplicate_exact_copies` | `src-tauri/src/all_duplicates.rs` |
| `duplicates_delete_preview`, `remove_duplicates_and_delete_files`, the code shared with `remove_from_collection_and_delete_files` | `src-tauri/src/delete_files.rs` |
| Hand-over of playlists and cues, `Writer::delete_tracks_handing_over` | `crates/rbl-db/src/write.rs` |
| Command registration | `src-tauri/src/lib.rs` |
| Menu item `all-duplicates`, label key `All Duplicates…` | `src-tauri/src/menu.rs`; `src/lib/menu.ts`, `src/lib/nativeMenu.ts` |
| Screen | `src/views/library/AllDuplicates.tsx`, opened from `src/app/App.tsx` |
| Ticks, the copy that stays (`removalsOf`), size format, confirmation text, report over slices | `src/lib/allDuplicates.ts` |
| Slices and the report's wording | `removeInSlices`, `removedFilesReport` in `src/lib/bulkJobs.ts` |
| Wire types and calls | `src/ipc/types.ts`, `src/ipc/client.ts`, `src/ipc/backend-mock.ts` |

The menu item sits in the File menu directly after `missing` (Display All
Missing Files). `src/lib/menu.ts` registers it with `writes: false`,
so it opens on a read-only library too.

## Input

From the library index (`crates/rbl-index`), one value per row:

| Column | Used for |
| --- | --- |
| `title_folded`, the artist's folded name | The key of a bucket. The same folding `find_duplicates` uses (`fold`): case, accents, punctuation and symbols aside. |
| `length_sec` | Whole seconds. The gap rule, the length test, the cut-off test. |
| `file_type` | rekordbox's own code: 1 MP3, 4 M4A, 5 FLAC, 11 WAV, 12 AIFF. |
| `bit_depth`, `sample_rate`, `bitrate` | Bits, Hz, kbps. 0 means the library does not say. |
| `file_size` | Bytes as the library recorded them. Sent as `sizeBytes`, used by criterion 8, and by the cut-off test only when the file is not there. |
| `folder_path` | The file. |

From the disk, once per listed track (`file_len`): `std::fs::metadata` of
the path. A regular file gives its size and `present: true`; anything else,
and an empty path, gives `present: false`.

## Detection

`groups` in `all_duplicates.rs`:

1. A row is skipped when its folded title is blank after trimming, when
   its `length_sec` is 0, or when it has no id or the id 0. A length that is not known
   is not near any other, and a row without an id cannot be named to the
   screen or to a delete.
2. The other rows go into buckets by (folded title, folded artist). A track
   without an artist has the empty string as its artist.
3. Inside a bucket the rows are sorted by `length_sec`. A new group starts
   wherever the difference to the first row of the group is `GAP_SEC` (3) or more. A
   difference of 0, 1 or 2 seconds joins.
4. Groups of fewer than two rows are dropped.
5. The groups are ordered by folded title, then folded artist, then the
   shortest length in the group, so the list is the same from one read to
   the next.

So every two tracks of a group are less than 3 seconds apart. Of lengths
300, 302 and 304 the first two are a group; 304 is 4 seconds from 300 and
starts the next one.

## Quality order

`ranked` returns a group's tracks best first. `quality` builds one tuple
per track and the greater tuple wins, compared field by field:

| Position | Field | Value |
| --- | --- | --- |
| 1 | present | The file is on the disk as a regular file. |
| 2 | whole | `!cut_off && length_sec + 1 >= longest` |
| 3 | lossless | The format is `FLAC`, `WAV` or `AIFF`. |
| 4 | bit depth | `bit_depth` for a lossless file, else 0. |
| 5 | sample rate | `sample_rate` for a lossless file, else 0. |
| 6 | uncompressed | The format is `WAV` or `AIFF`. |
| 7 | AIFF | The format is `AIFF`. |
| 8 | bitrate | `bitrate` for a lossy file, else 0. |
| 9 | file size | `file_size` from the index, not the size on the disk. |

Positions 1 and 2 together are criterion 1 of the user's order, complete:
the wire field `complete` is `present && whole`. Positions 3 to 9 are
criteria 2 to 8. Keeping the two apart gives this order:

| Copies | Order |
| --- | --- |
| Present and whole (`complete`) | First. |
| Present, not whole | After every complete copy. |
| Missing, whole by the library's records | After every present copy. |
| Missing, not whole | Last. |

So a copy whose file is gone never comes before one whose file is there,
and a group whose files are all gone, as on a drive that is not connected,
is still ordered by what the library knows.

- **`longest`** (`longest_sound`): the length a group's copies are held
  to. It is the greatest `length_sec` among the copies that are present and
  not cut off. If there is none, the greatest among the copies that are not
  cut off. If there is none either, the greatest of all. A copy that is cut
  off or missing does not make a whole copy look short.
- **Tolerance:** 1 second. A track is short when `length_sec + 1 <
  longest`, that is 2 or more whole seconds under it.
- **Tie-break:** the rows are put in the library's row order first and the
  sort by quality is stable, so of two tracks with equal tuples the lower
  row is first.
- **Group header:** `title` and `artist` are those of the first, best
  track, as displayed.

### Format

| `file_type` | Format | Lossless |
| ---: | --- | --- |
| 1 | `MP3` | no |
| 4 | `M4A` | no |
| 5 | `FLAC` | yes |
| 11 | `WAV` | yes |
| 12 | `AIFF` | yes |
| any other | The file extension in capitals; `AIF` reads as `AIFF`; no extension gives `""`. | Only when that gives `FLAC`, `WAV` or `AIFF`. |

### Cut-off test

A file of 0 bytes is cut off in every format. Beyond that the test is only
for the uncompressed formats, `WAV` and `AIFF` (`truncated`).

| File | Size the test uses |
| --- | --- |
| There | Its size on the disk. |
| Not there, `file_size` above 0 | The index's `file_size`. |
| Not there, `file_size` 0 | None: the size is unknown and the copy is not cut off. |

The index has no channel count, so it is derived from the bitrate, and
believed only when the bitrate fits. In whole numbers:

```text
channel_bits  = sample_rate * bit_depth
bit_rate      = bitrate_kbps * 1000
channels      = (bit_rate + channel_bits / 2) / channel_bits
second_bits   = channels * channel_bits
fits          = second_bits > 0 and |bit_rate - second_bits| * 50 <= second_bits
promised_bits = max(length_sec - 1, 0) * second_bits
cut_off       = fits and size * 8 * 100 < promised_bits * 98
```

That is `size < 0.98 × (length_sec − 1) × sample_rate × channels ×
bit_depth / 8`.

| Number | Meaning |
| --- | --- |
| 98 % | A file is cut off below 98 % of the size its length promises. |
| − 1 second | The index holds whole seconds, so one second is taken off first. A whole file is never flagged. |
| `channels` | The bitrate divided by the bitrate of one channel, rounded to the nearest whole number. |
| 2 % (`* 50`) | The bitrate must be within 2 % of that many channels. Samples stored wider than their bit depth, 24 bits in 32, would otherwise give a channel too many. |
| Not cut off | `sample_rate` or `bit_depth` is 0, `channels` comes out as 0 (a `bitrate` of 0, or under half of one channel's), or the bitrate does not fit. |

Worked examples:

| Bit depth | Sample rate | Bitrate | Result |
| ---: | ---: | ---: | --- |
| 16 | 44,100 | 1,411 | `channel_bits` 705,600, `channels` 2, fits. A second is 176,400 bytes; at 300 s the file is cut off below `0.98 × 299 × 176,400 = 51,688,728` bytes. |
| 24 | 44,100 | 2,117 | `channels` 2, `second_bits` 2,116,800, fits. |
| 24 | 44,100 | 2,822 | 24 bits stored in 32. `channels` rounds to 3, `second_bits` 3,175,200, more than 2 % off: the test says nothing. |

## Exact copies

`duplicate_exact_copies` takes one group's ids and returns the sets of two
or more whose files are identical byte for byte (`exact_copies`).

1. An id that is not in the loaded library is dropped. The path is the
   index's `folder_path`.
2. A track is in no set when its path is not absolute, its id was already
   named, `std::fs::metadata` fails (the file is missing) or the path is
   not a regular file.
3. Two files are identical when their sizes on the disk are equal and
   either:
   - they are the same file: the same path text, or the same file identity
     from `rbl_core::durable::file_identity_at` (on Windows the volume
     serial number and the file index). Nothing is read; or
   - a streamed comparison finds no difference: both files are read in
     steps of `CHUNK` (1 MiB) with `std` only, and the comparison stops at
     the first step that differs.
4. Each file joins the first set whose first member it is identical to, or
   starts a new one. Identical is transitive, so the first member speaks
   for its set.
5. Sets of one are dropped. Ids keep the order they were given in; sets
   come in the order of their first member.

| Case | Result |
| --- | --- |
| Sizes on the disk differ | Not compared, not identical. |
| A file cannot be opened or read | Identical to no other. |
| An id that names no track, a relative path, a missing file, a folder | In no set. |
| Any of the above | Never an error. |

## Delete

`remove_duplicates_and_delete_files` and
`remove_from_collection_and_delete_files` are one function,
`remove_and_delete`, called with `take_along` false and true.

### Shared

1. **The write.** `permanent_edit` with `Touched::Tracks`, under the edit
   gate. Inside the write, `removal` settles the plan: the live tracks
   among the ids, and each distinct file of this machine (an absolute
   path) they are on. Then `delete_tracks_handing_over` hands playlists and
   cues over where a copy stays, and soft-deletes the tracks and every
   playlist membership, as Remove from Collection does.
2. **If the write fails,** the command returns the error and no file is
   touched.
3. **No undo.** `permanent_edit` clears the edit history, Undo and Redo,
   and emits `library:changed` and `edit-history:changed`.
4. **The files,** only after the write is committed and the library is
   read again. `delete_unshared` handles each file of the plan; the table
   under [Per file](#per-file) says how.
5. **Only regular files.** `delete_regular_file` reads the path with
   `symlink_metadata`, so a link is seen as a link. A folder or a link is
   refused, and on Windows a read-only file too. The only delete call is
   `std::fs::remove_file`, so no folder is ever deleted.
6. **File failures never fail the command.** The tracks are gone by then;
   each file left on the disk is reported with a reason.

Two paths are one file in `removal` when they have the same folded key
(`same_file_key`: on Windows `/` reads as `\` and case is ignored;
elsewhere the path itself) and are the same text or open as the same file
(`is_known`). Several named tracks on one file are one entry in the plan.

### Differences

| | `remove_from_collection_and_delete_files` | `remove_duplicates_and_delete_files` |
| --- | --- | --- |
| Tracks removed | The named ones and every other live track on one of their files (`extra`) | Only the named ones |
| Playlists and cues | Go with the track | Go to the copy that stays, where one is named; see [below](#hand-over-to-the-copy-that-stays) |
| A file a track still in the collection is on | `failed`, with a reason | `kept` |
| How "still on it" is tested | `Live::has_key`: the folded key | `Live::standing`: the folded key, then the file's identity against every path that may be another spelling of it |
| When that cannot be tested | Does not arise | The file stays; `failed` with a reason |
| When it is tested | After the write | Inside the write, and once more after it |

The first row is the reason for the second command: the existing one
would remove the unticked best copy when one file is in the collection
under two tracks.

### Hand-over to the copy that stays

`remove_duplicates_and_delete_files` names, for each track, the copy that
stays (`keep`). That copy takes over the track's playlists and cues before
the track goes. `remove_from_collection_and_delete_files` hands nothing over.

| Step | Where |
| --- | --- |
| `keep` is the first track of the group that is not ticked, or `null` when every one is | `removalsOf` in `src/lib/allDuplicates.ts` |
| Tracks with a `keep` become pairs (track, kept copy) | `remove_duplicates_and_delete_files` |
| The pairs are checked, then worked off in order | `hand_over` in `crates/rbl-db/src/write.rs`, called by `Writer::delete_tracks_handing_over` |
| Playlists, then cues, of one pair | `hand_over_playlists`, `hand_over_cues` |

It all happens in the transaction that deletes the tracks, so the library
never holds one without the other. Before anything is written every `keep`
is checked. One that is among the tracks to delete, or that is no live track,
refuses the whole call with `DbError::Conflict`: no track is removed and no
file is deleted. A track that is not live hands nothing over and is no error.

Pairs are worked off in the order they were sent, best copy first. Of two
copies that hand over to one track, the first one's place and cues win,
because the second one finds them there.

**Playlists.** For each live playlist that holds the deleted copy and not the
kept one, a new `djmdSongPlaylist` row for the kept copy gets the `TrackNo`
of the deleted copy's row, the lowest one when it is there more than once.
The delete then removes the old row and renumbers the playlist. Intelligent
playlists and folders are passed over. A playlist the kept copy is already in
does not change, apart from the gap that closes.

**Cues.** Live cues of the deleted copy, in track order:

| Cue | Handed over when |
| --- | --- |
| Hot cue or hot cue loop | The kept copy has no live cue on that pad. |
| Memory cue | The kept copy has no plain memory cue within `SAME_MEMORY_CUE_MS` (50) of it, and fewer than `MEMORY_CUE_LIMIT` (10) memory cues and loops. |
| Memory loop | The same, compared with memory loops only, and only one with both ends within 50 ms counts as the same. |
| Active Loop | As a memory loop. It stays the Active Loop when the kept copy has none; else it goes over as a plain memory loop. |

- **What a cue is compared with:** the memory cues the kept copy had before
  this pair. Two cues of one deleted copy that are close together both go.
- **The end of the track:** the kept copy's `Length` is whole seconds with
  the rest cut off, so a cue is past the end from `(Length + 1) * 1000` ms.
  Such a cue is left out. A loop that only ends there is cut to `Length *
  1000` ms and loses its beat length (`BeatLoopSize` 0); if it starts at or
  after that point it is left out. With `Length` 0 nothing is past the end.
- **What is copied:** start, end, colour, comment, `ActiveLoop`,
  `BeatLoopSize`, `CueMicrosec`. The row has its own ID and UUID and the kept
  copy's `ContentUUID`. The MPEG frame and seek columns say where the cue is
  in the other copy's file, so they are not copied.
- **Times are not shifted.** Nothing compares the audio of the two copies.
- **The kept copy's own cues** are never changed. The deleted copy's rows stay
  as they are, as every delete leaves them.

Everything else about the deleted copy, such as rating, colour, comment, My
Tag, play count, history and beat grid, is not handed over. The library is
read again as a whole after the write (`Touched::Tracks`), so every view
shows the new playlist places and cues.

### Whether a track that stays is on a file

`Live::standing(file)` answers `Used`, `Free` or `Unsure`. `Live` holds
the files of the tracks that stay.

1. A track that stays has `file`'s folded key: `Used`. No file is opened.
2. Otherwise the candidates are collected: the paths of tracks that stay
   that may be another spelling of `file`.

   | `file`'s own file name | Candidates |
   | --- | --- |
   | Is no short name | Paths with the same file name (lower-cased), and every path with a short name. |
   | Is a short name | Every absolute path of a track that stays. |

   A short name is one with a `~` and a letter or digit after it, as
   `SONG~1.MP3` (`may_be_short`). Windows may keep it for a file of any other name.
3. No candidates: `Free`. No file is opened.
4. `file` is opened for its identity (`file_identity_at`). Nothing is
   there: `Free`. Any other error: `Unsure`.
5. Each candidate is opened. The same identity: `Used`, whatever the other
   candidates did. Another file, or nothing there: no effect. Any other
   error is remembered.
6. No candidate was the file: `Unsure` when an error was remembered, else
   `Free`.

`Identities` keeps the identity of each path asked about within one call,
so no path is opened twice. This covers a file reached under another
folder path, such as a mapped drive beside its network path or a path
through a junction, and a file reached under a short name.

### Inside the write and after it

Without `take_along`, `removal` runs `standing` for every file of the
plan against the tracks that are not named, while every row and every file
is still where it was:

| Standing | Goes to |
| --- | --- |
| `Free` | `files`: to be deleted after the write. |
| `Used` | `kept` |
| `Unsure` | `failed`, with "It could not be checked whether another track in the collection uses this file, so it was kept." |

After the write, `remove_and_delete` takes the edit gate again and holds
it from the read to the last delete, so no edit can put a track on one of
the files in between. `live_files` reads the file of every track still in
the collection, and `delete_unshared` runs `standing` once more for each
file left in `files`. A file a track is on is not deleted. If that read
fails, no file is deleted at all.

### Per file

For the files the write left in `files`:

| Case | Outcome in `remove_duplicates_and_delete_files` |
| --- | --- |
| The path is not absolute | Skipped; listed nowhere. |
| The collection could not be read after the removal | `failed`: "The collection could not be read to check that no other track uses this file, so it was kept." |
| A track still in the collection is on the file | `kept` |
| That could not be checked | `failed`: "It could not be checked whether another track in the collection uses this file, so it was kept." |
| A folder or a link | `failed`: "This is a folder or a link, not a regular file, so it was kept." |
| A read-only file on Windows | `failed`: "Access was denied: the file is read-only." |
| The file is not there | `failed`: "The file was already gone." |
| A sharing or lock violation on Windows | `failed`: "The file is in use, so it could not be deleted." |
| Permission denied | `failed`: "Access to the file was denied." |
| Any other error | `failed`: "The file could not be deleted: " and the system's message. |
| Otherwise | Deleted; listed in `deleted`. |

The command's `kept` is what the write set apart followed by what the
check after it kept. Its `failed` is the files the write could not check
followed by the failures above.

### Preview

`duplicates_delete_preview` reads only. It runs the same `removal` without
`take_along`, so a file counts as kept by the very test the write applies.

| Field | From |
| --- | --- |
| `tracks` | The live tracks among the ids. |
| `kept` | The files `removal` set apart as `Used` or `Unsure`. |
| `files`, `bytes` | The files `removal` left as `Free` that are regular files `delete_regular_file` would accept, and their sizes on the disk. |

A file that is missing, a folder, a link or read-only on Windows counts
for nothing. The delete settles its own list inside the
write: a preview that is stale by then changes the question, not what is
deleted.

## IPC commands

Four Tauri commands. DTO fields are `camelCase`; the JS argument key is
`tracks`. Ids are display id strings (the library `ContentID`). All four
run inside `blocking`. Errors are the existing `AppError` JSON
`{ kind, message, detail? }`.

| Command | Arguments | Returns | `Backend` method |
| --- | --- | --- | --- |
| `all_duplicates` | none | `AllDuplicates` | `allDuplicates()` |
| `duplicate_exact_copies` | `tracks: string[]` | `string[][]` | `duplicateExactCopies(tracks)` |
| `duplicates_delete_preview` | `tracks: string[]` | `DuplicatesDeletePreview` | `edits.duplicatesDeletePreview(tracks)` |
| `remove_duplicates_and_delete_files` | `tracks: DuplicateRemoval[]` | `RemovedDuplicates` | `edits.removeDuplicatesAndDeleteFiles(tracks)` |

`DuplicateRemoval` (`DuplicateRemovalDto` in Rust):

| Field | Type | Meaning |
| --- | --- | --- |
| `track` | `string` | The track to delete. |
| `keep` | `string \| null` | The copy that stays and takes over its playlists and cues, or `null` when none stays. |

`AllDuplicates`:

| Field | Type | Meaning |
| --- | --- | --- |
| `generation` | `number` | The library generation the list was made from. It is read before the library, so a list from an older library never carries a newer number. |
| `groups` | `AllDuplicateGroup[]` | Every group. There is no limit. |

`AllDuplicateGroup`:

| Field | Type | Meaning |
| --- | --- | --- |
| `title` | `string` | Of the first track, as displayed. |
| `artist` | `string` | Of the first track, as displayed. |
| `tracks` | `AllDuplicateTrack[]` | Best first; always two or more. |

`AllDuplicateTrack`:

| Field | Type | Meaning |
| --- | --- | --- |
| `id` | `string` | The display id. |
| `path` | `string` | The file a delete would act on. |
| `format` | `string` | `MP3`, `M4A`, `FLAC`, `WAV`, `AIFF`, the extension in capitals, or `""`. |
| `lossless` | `boolean` | `FLAC`, `WAV` or `AIFF`. |
| `bitDepth` | `number` | Bits; 0 when unknown. |
| `sampleRate` | `number` | Hz; 0 when unknown. |
| `bitrate` | `number` | kbps; 0 when unknown. |
| `durationSec` | `number` | Whole seconds. |
| `sizeBytes` | `number` | As the library recorded it, not as the disk has it now. |
| `present` | `boolean` | The file is on the disk as a regular file. |
| `complete` | `boolean` | Criterion 1 of the quality order: present, not cut off, and not over a second shorter than `longest`. |

`duplicate_exact_copies` returns an array of sets; each set is an array of
two or more ids. An empty array means no exact copies.

`DuplicatesDeletePreview`:

| Field | Type | Meaning |
| --- | --- | --- |
| `tracks` | `number` | How many of the ids are live tracks in the collection. |
| `files` | `number` | Distinct files that would be deleted now. |
| `bytes` | `number` | Their size on the disk, added up (`u64` in Rust). |
| `kept` | `number` | Distinct files that would stay because a track that is not named is on them, or because that cannot be checked. Not in `bytes`. |

`RemovedDuplicates`:

| Field | Type | Meaning |
| --- | --- | --- |
| `generation` | `number` | The library generation after the removal. |
| `removed` | `number` | Tracks this call took out of the collection. An id that names no live track is not counted. |
| `deleted` | `string[]` | Files deleted from the disk. |
| `kept` | `string[]` | Files left because a track still in the collection is on them. |
| `failed` | `{ path: string; reason: string }[]` | Files that could not be deleted, and files kept because it could not be checked that no track still in the collection is on them. Each has an English sentence. |

Errors:

| Case | Result |
| --- | --- |
| `all_duplicates` or `duplicate_exact_copies` before the library has loaded | `notFound`: "The library has not finished loading yet." |
| `remove_duplicates_and_delete_files` while edits are refused | The write's own error, for example `readOnly`. No track is removed and no file is deleted. |
| `remove_duplicates_and_delete_files` with a `keep` that is one of the `tracks` | `conflict`: "The copy that should stay is itself marked for deletion, so its duplicates were not deleted." Nothing is written or deleted. |
| The same with a `keep` that is no live track | `conflict`: "The copy that should stay is no longer in the collection, so its duplicates were not deleted." Nothing is written or deleted. |
| A file that cannot be deleted | Not an error: an entry in `failed`. |
| An id that is not live | Not an error: left out. |

## The screen

`AllDuplicates.tsx` never re-sorts a group: the first track is the best.

| Behaviour | Detail |
| --- | --- |
| Reading | On open, when the `generation` prop changes (not while a delete runs), and after a delete. An older read that answers late is dropped. |
| Ticks | `keepListed`: a re-read keeps a tick only when the track is still listed and the best copy of its group is the one it was in the list the tick was made on. A group that is ranked anew loses every tick. |
| Keys | A group's key is its track ids joined with `,`; a row's key is its track id. |
| Rendering | Each group is a memoized section with `content-visibility: auto`; there is no virtual list. |
| Quality column | `qualityOf`: `24-bit / 96 kHz` for lossless with unknown parts left out, `320 kbps` for lossy. |
| Markers | "Missing" when `!present`; else "Incomplete" when `!complete`; "Exact copy" when the id is in a returned set. |
| Footer | Groups, tracks, ticked count and the sum of the ticked tracks' `sizeBytes`. |

### `select all lowest quality`

1. `allButBest` replaces the ticks at once: every track of every group but
   its first. It works on the newest read, even when that is not drawn
   yet, so the ticks match the list later re-reads compare them with.
2. A comparison run starts after the one before it has ended. It takes the
   groups for which `needsByteComparison` is true (two or more `present`
   tracks with equal `sizeBytes`) and that are not in the cache yet.
3. For each such group, one at a time, it calls `duplicateExactCopies` with
   the group's ids and shows "Comparing files {done} of {total}…".
4. The returned ids are marked "Exact copy". The group's key goes in the
   cache, so it is not read again while the screen is open.
5. A call that fails marks nothing and is not cached; the next click tries
   again. Closing the screen, or a newer run, ends the run at its next
   group.

The comparison never changes a tick.

### `DELETE SELECTED PERMANENTLY`

1. The button is disabled, in this order of precedence, when `readOnly` is
   set, while a delete is being asked about or runs, and when nothing is
   ticked. Each has a hover reason. A click while a newer read is not
   drawn yet does nothing: that read may rank a group anew.
2. `duplicatesDeletePreview(ids)`. With `tracks === 0` the screen says "The
   ticked tracks are no longer in the collection." and asks nothing.
3. One `backend.confirm` with the title "All Duplicates" and the buttons
   "Delete" and "Cancel". `deleteQuestion` builds the text: "Delete {count}
   tracks permanently ({size})?" (or the singular for one track), what
   that means, what becomes of the playlists and cues, and, when
   `kept > 0`, how many files stay. `{count}` is `preview.tracks`, `{size}`
   is `preview.bytes` formatted. That playlists and cues move is said when a
   removal has a `keep`, that they are lost when one has `null`; both can
   appear.
4. The delete waits until a running comparison has let go of its files.
5. `removeInSlices` sends the removals in slices of `REMOVE_SLICE` (100), one
   `removeDuplicatesAndDeleteFiles` call per slice, with "Deleting {done}
   of {total}…" after each. Closing the screen aborts between two slices;
   slices already sent stay done.
6. `addRemovedDuplicates` adds up `removed`, `deleted`, `kept` and
   `failed`. `removedDuplicatesFiles` then drops from `kept` every path
   that a slice deleted and lists a kept path once. It compares paths
   folded (`/` as `\`, case ignored) and shows them as they came.
7. `removedFilesReport` words the result: a status line, and when a file
   was not deleted a message box (`backend.tell`, title "All Duplicates")
   with one line per file, `path: reason`. A kept file has the reason
   "Another track in the collection still uses this file, so it was kept."
8. If a slice failed, the slices before it are still reported, the box
   ends with "The run then failed; the error follows on the status line.",
   and the error takes the status line.
9. `onWrote` hands the status line to the app, which reads the playlist
   tree again, and the screen reads its list again.

A file that several ticked tracks are on is deleted once, by the slice
with the last of them: the slices before it list it as `kept`, and step 6
takes it off that list.

### Size format

`formatSize`, with `mb = bytes / 1024²`:

| Range | Format | Example |
| --- | --- | --- |
| `mb >= 1023.5` | GB, one decimal (`mb / 1024`) | `1.8 GB` |
| `9.95 <= mb < 1023.5` | whole MB | `512 MB` |
| `mb < 9.95` | MB, one decimal | `0.4 MB` |

The switches sit where the rounded number changes, so a size never reads
`1024 MB` or `10.0 MB`. A negative or non-finite size gives `""`.

## Tests

All test data is synthetic. Files are made in `tempfile::tempdir()`.

| Module | Test | Covers |
| --- | --- | --- |
| `all_duplicates::tests` | `copies_share_a_title_and_an_artist_and_are_less_than_three_seconds_apart` | The gap rule, lengths 0, 2 and 4 seconds from the first, an extended version kept apart, length 0 and blank titles left out, the folding, the 1-second tolerance. |
| | `each_criterion_of_the_quality_order_decides_in_its_turn` | Each of the eight criteria deciding once, against the row order and the next criterion. |
| | `a_cut_off_aiff_loses_to_a_complete_mp3_and_a_whole_one_does_not` | The cut-off test on the size on the disk, a recorded size of 0, the "says nothing" cases, 24 bits stored in 32, the extension fallback. |
| | `an_empty_file_never_comes_before_one_that_holds_audio` | A file of 0 bytes is cut off in every format. |
| | `a_copy_that_is_cut_off_or_gone_does_not_make_a_whole_copy_look_short` | `longest_sound`: a cut-off or missing longer copy; a group whose files are all gone ordered by the library's records. |
| | `a_copy_whose_file_is_gone_never_comes_before_one_that_is_there` | Present before missing; a track without a path. |
| | `a_row_without_an_id_is_in_no_group` | The id rule of detection. |
| | `copies_of_one_quality_stay_in_the_row_order_of_the_library` | The tie-break. |
| | `exact_copies_are_files_of_one_size_with_the_same_bytes` | Equal size with equal and unequal bytes, a difference in the last byte past one chunk, one file under two tracks, a missing file, a relative path, a repeated id, a folder. |
| | `the_commands_read_the_loaded_library` | Both commands through the app state, the wire field names, an id that names no track. |
| `delete_files::all_duplicates_tests` | `only_the_named_duplicates_leave_and_a_file_another_track_is_on_stays` | The preview numbers, a refused removal, only the named tracks leaving, a file kept under another spelling and under another path to the same file, a folder never deleted, the `failed` reasons. |
| | `a_file_stays_when_a_live_track_is_on_it_or_when_that_cannot_be_checked` | Every branch of `Live::standing`, the short-name rules and the ceiling of another file name that is no short name. |
| | `playlists_and_cues_go_to_the_copy_that_stays_or_nothing_is_deleted` | The command from its JSON to the reloaded index: the kept copy in the deleted copy's place with its cues, a `keep` that is gone or ticked refused with nothing deleted, `keep: null`. |
| | `nothing_is_deleted_when_the_collection_cannot_be_read_and_only_a_file_of_this_machine_is_touched` | `delete_unshared` without a read of the collection; relative, empty and streaming paths passed over. |
| | `a_file_several_ticked_tracks_are_on_goes_once_and_only_when_the_last_of_them_leaves` | One delete for two tracks on one file; a file kept until its last track leaves in a second call. |
| `delete_files::tests` | `removal_takes_every_track_on_a_selected_file_and_deletes_the_files_but_never_a_folder` | The existing command, unchanged. |
| `crates/rbl-db/tests/writes.rs` | `hand_over_puts_the_kept_copy_in_the_place_of_the_deleted_one` | Playlist places with two deleted copies, a kept copy that is a member already, a copy held twice, intelligent playlists and folders, the shape and update number of the new row. |
| | `hand_over_copies_the_cues_the_kept_copy_has_room_for` | Pads, the 50 ms rule, the Active Loop, the end of the track, what of a cue is copied, the kept copy's own cues unchanged. |
| | `hand_over_tells_a_memory_loop_from_a_plain_cue_at_the_same_place` | Loops and plain cues compared apart. |
| | `hand_over_fills_a_track_up_to_ten_memory_cues` | The limit, in track order, and a length that is not known. |
| | `hand_over_to_a_copy_that_does_not_stay_is_refused_and_writes_nothing` | Both refusals, with a good pair before the bad one. |

Frontend, with vitest:

| File | Covers |
| --- | --- |
| `src/lib/allDuplicates.test.ts` | `allButBest`, `removalsOf`, `keepListed` (a group ranked anew included), `needsByteComparison`, `groupKey`, `tickedTotals`, `formatSize`, `qualityOf`, `deleteQuestion`, the report over several slices and its path folding. |
| `src/views/library/AllDuplicates.test.tsx` | The list and its hover texts, ticks across a re-render without the row count growing, ticks dropped when a re-read ranks a group anew, `select all lowest quality` and the comparison, the disabled states, the confirmation with count and size, the delete flow, a run against the app's mock backend. |
| `src/lib/menu.test.ts`, `src/lib/nativeMenu.test.ts` | The `all-duplicates` action on a read-only library, the menu label. |
| `src/ipc/backend-mock.test.ts` | The mock's four methods. |

In CI (`.github/workflows/build-windows.yml`):

| Step | What gates |
| --- | --- |
| "Lint and test All Duplicates and the rbxtrakt name (frontend)" | ESLint with `--max-warnings 0` on the screen's files, the IPC files, the menu files, `src/app/App.tsx` and `e2e/app.spec.ts`, and vitest on the test files above. It also runs `src/lib/bulkJobs.test.ts` and `src/i18n/index.test.ts`. A test file that is not found fails the step. |
| "Clippy Last played crates" | Any Clippy diagnostic in `all_duplicates.rs` or `delete_files.rs`. |
| "Test Last played crates" | The filters `all_duplicates::` and `delete_files::`, run from the `rbxport` lib test executable. The second selects both modules of `delete_files.rs`. A filter that selects no test fails. |

`src-tauri/tests/menu.rs` checks that the menu carries the id
`all-duplicates`. Its checks are compiled for macOS only, so the Windows
workflow does not run them.

## Open points

One behaviour is as the code has it now and has not been decided as final.

- **Missing files are listed and ticked.** A track whose file is not found
  is in its group, ranks after every copy that is there, and is ticked by
  `select all lowest quality`. With a drive that is only not connected,
  the delete removes those tracks from the collection, with their grids;
  their playlists and cues go to the copy that stays, and their files are
  not touched. The user guide tells the reader to connect every drive first.

## Known limits

- **M4A is lossy, whatever is in it:** rekordbox writes `file_type` 4 for
  AAC and for ALAC alike, so an ALAC file ranks as a lossy file, by its
  bitrate.
- **Whole seconds:** the index holds lengths in whole seconds. The gap
  rule, the 1-second tolerance and the minus one second of the cut-off
  test all work on those.
- **Length 0, blank titles, rows without an id:** such a track is in no
  group, so it is never listed, whatever else it shares.
- **No audio comparison:** detection is title, artist and length. Two
  different recordings that agree on those are one group.
- **Cut-off test:** apart from an empty file, only `WAV` and `AIFF`, and only when the index has a
  bit depth, a sample rate and a bitrate that fits a whole number of
  channels. The channel count is derived, not read.
- **Cue times are copied as they are:** copies of one group can start at a
  different point of the audio, and then every cue that is handed over is off
  by that difference. The 50 ms rule is on the times too, so such a cue is
  not recognised as one the kept copy has.
- **Sizes on record:** criterion 8, the footer and `needsByteComparison`
  use the index's `file_size`. A group whose recorded sizes differ is not
  compared, even if the files on the disk are identical.
- **"Exact copy" is per group, not per set:** the screen marks every id in
  any returned set. Two separate pairs in one group carry the same marker.
- **Same file under another file name that is no short name:** not recognised as
  in use, so the file is deleted. That is a hard link or a link to the
  file under another name, a name with a trailing dot or space, and a name
  NTFS folds and Rust's `to_lowercase` does not.
- **A path at which nothing is found right now:** a track that stays whose
  path is on a mapped drive that is not connected is taken for another
  file.
- **A ticked file with a short name of its own:** that call opens every file
  of the collection once.
- **No size limit:** `all_duplicates` returns every group in one answer and
  looks at one file per listed track. On a slow share that takes time, and
  there is no progress display for it.
- **Preview and delete are two reads:** the count and the size in the
  confirmation describe the collection at that moment.
- **Path folding in the report:** `removedDuplicatesFiles` folds paths on
  every platform. On a case-sensitive disk, two files whose paths differ
  only in case count as one there.
- **English status line:** the status line after a delete comes from
  `removedFilesReport` and is English in every language, and the backend's
  reasons in `failed` are English sentences.
