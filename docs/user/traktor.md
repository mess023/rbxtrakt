# Traktor Pro

[Documentation](../README.md)

RBXport can copy its collection to Traktor Pro 4 in Traktor's own collection
format (NML), and import a Traktor collection. There is no live link: each
action is a one-time copy in one direction.

RBXport writes NML version 20, the version Traktor Pro 4 itself writes.

## The three File menu items

| Menu item | What it does | Before you start |
| --- | --- | --- |
| **Export Collection for Traktor (nml)…** | Writes the whole collection to a new `.nml` file wherever you save it (suggested name `rbxport for Traktor.nml`). Traktor's own collection is not touched. | None. Afterwards, load the file in Traktor with **Import another Collection** (right-click **Track Collection**). |
| **Write into Traktor collection…** | Merges the collection into Traktor's own `collection.nml`, after a backup. | Quit Traktor. |
| **Import Traktor collection (nml)…** | Reads a `collection.nml` (or an exported `.nml`) and adds only what the library lacks. | Quit rekordbox, as for any library edit. |

The separate export refuses to save over Traktor's own collection: the
`collection.nml` RBXport detects, or any `collection.nml` in a
`Traktor <version>` folder. The message points you to **Write into Traktor
collection…**, which backs the file up first and keeps what Traktor holds.

Each action lists the tracks it left out, with the reason, in a dialog
afterwards. Export leaves out a track with no file path or one that is not on
a local disk; import leaves out a track whose file is not there. The import
dialog also opens to count hot cues moved to memory cues, Traktor beat grids
left to analysis, and Traktor's skipped `AutoGrid` cues.

## Write into Traktor collection

1. RBXport proposes `collection.nml` in the newest
   `Documents/Native Instruments/Traktor <version>/` folder. Keep it or choose
   another file.
2. Confirm **Write**.
3. RBXport copies the file to `Backup/rbxtrakt/collection_<date>-<time>.nml`
   next to it. An earlier backup is never overwritten. This is not Traktor's
   own `Backup/Collection` folder, which Traktor rotates.
4. RBXport merges its collection in and replaces the file in one step. The
   status line shows how many tracks and playlists were updated and added,
   how many hot cues beyond H became memory cues, and the backup path.

Nothing is written when:

| Situation | Message |
| --- | --- |
| Traktor is running, at the start or at the end of the export | Quit Traktor before writing into its collection. |
| The file changed (size or modification time) while the export was built | The Traktor collection changed while exporting. Nothing was written; try again. |
| The backup could not be made | The Traktor collection could not be backed up; nothing was written. |
| The file is not a Traktor collection | That is not a Traktor collection. |
| The file ends before the collection does, or holds fewer tracks than it declares | The Traktor collection is incomplete or damaged; nothing was written. |

How the merge treats Traktor's data:

| Item | Result |
| --- | --- |
| Track already in Traktor (matched by file path) | RBXport's value wherever RBXport has one; Traktor's value where RBXport's is empty. Play count: the higher of the two. Release date: changed only when the year differs. Date added, bitrate, size and length stay Traktor's. |
| Hot cues of a matched track | Merged per slot. RBXport's cue takes each slot it fills; Traktor's cues and loops in the other slots stay, with their colours, Traktor's `AutoGrid` cue among them; when RBXport's grid replaces Traktor's, that cue moves to RBXport's first grid marker. |
| Memory cues and loops of a matched track | Traktor's stay, unless RBXport has one of the same kind (cue or loop) within 1 ms, which replaces it. |
| Fade-in, fade-out and load markers | Always kept. One in a slot RBXport fills becomes a memory marker. |
| Beat grid and BPM of a matched track | Replaced when RBXport has a grid; otherwise Traktor's grid and BPM stay. RBXport's BPM is written without a grid only where Traktor has no grid. |
| Traktor-only data | Kept: analysis values, stems, smart playlists, `_LOOPS`, `_RECORDINGS` and anything else RBXport does not write. |
| Track not in Traktor | Added. |
| Playlist or folder | Matched by name under the same parent. A matched playlist lists RBXport's tracks in RBXport's order, then the tracks only Traktor had. Nothing is removed. |

## What carries over

| Data | RBXport → Traktor (export and write) | Traktor → RBXport (import) |
| --- | --- | --- |
| Title, artist, album, track number, genre, label, comment, remixer | Yes | Yes |
| Composer | Written as Traktor's Producer | Read from Producer |
| Mix name | Yes | No |
| Play count, year | Yes | Yes |
| Date added, bitrate, file size, length | Yes | No; RBXport reads them from the file |
| Rating | Yes | Yes, rounded to the nearest star |
| Track colour | Yes, see [colours](#track-colours) | Yes, see [colours](#track-colours) |
| Key | Yes; a key RBXport cannot read is left out | Yes, from Traktor's numeric key; when that is missing, from key text such as `Am` (Open Key text such as `10m` is not read) |
| BPM | The beat grid's first tempo, else the stored BPM; a write changes it only with the grid (see above) | Only onto a track without a BPM, and only between 20 and 400 |
| Beat grid | One marker per constant-tempo section; more than 16 sections become one marker at the average tempo. Locked, so Traktor's analysis does not overwrite it. | No. The report counts these tracks; analysis sets the grid. |
| Hot cues A–H | Traktor hot cues 1–8 | Traktor hot cues 1–8 become A–H; a cue whose slot is taken, or with a slot number above 8, becomes a memory cue |
| Hot cues I–P | Memory cues (Traktor has 8 hot cue slots); the status line counts them | Not applicable |
| Memory cues | Yes; one at the same position as an exported hot cue (within 1 ms) is left out as a duplicate | Yes |
| Loops | Yes, as hot or memory loops like cues | Yes; a loop whose length rounds to 0 ms becomes a cue point |
| Fade-in, fade-out and load markers | Not applicable | Become plain cues |
| Cue names | Yes; an unnamed cue gets Traktor's `n.n.` | Yes, except Traktor's placeholders `n.n.`, `AutoGrid` and `Beat Marker` |
| Traktor's `AutoGrid` cue | Not applicable | Skipped: every cue named `AutoGrid`, in any letter case and of any cue type, wherever it sits. The report counts them. |
| Cue colours | No | No |
| Playlists and folders | Yes, the same tree | Yes |
| Intelligent playlists | As a plain playlist of the tracks the rule matches now | Not applicable |
| Traktor smart playlists | Kept by a write | Skipped and named in the report |
| `_LOOPS`, `_RECORDINGS` | Kept by a write | Skipped |
| Histories, Tag List, My Tags, artwork | No | Not applicable |

### Track colours

| RBXport | Pink | Red | Orange | Yellow | Green | Aqua | Blue | Purple |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Traktor colour number | 7 | 1 | 2 | 3 | 4 | 5 | 5 | 6 |

Aqua and Blue share Traktor's 5, which imports as Blue. Which colour each
Traktor number shows is not confirmed yet; see [Open questions](#open-questions).

## Import: only fill in what is missing

1. A track whose file is not in the library is imported from the file first.
   It then takes every non-empty Traktor value that differs from the file's tags.
2. A track already in the library keeps every value it has. A tag is written
   only where the library's is empty. On Windows, a path that differs from a
   library track's only in letter case (A–Z) finds that track; when two or more
   tracks match that way, the track is skipped and reported.
3. BPM follows its own rule: only onto a track without one (see the table above).
4. Cues and loops are added, never moved or removed. A Traktor cue within 5 ms
   of one the track already has, both cues or both loops, counts as already
   there, even when its hot cue slot is free.
5. A playlist or folder with the same name under the same parent is reused; a
   reused playlist gets only the tracks it lacks, at the end. Only tracks that
   were found or imported join playlists.
6. A value or track that cannot be written is reported, and the import goes on.
   The exception is rekordbox: if it starts during the import, the import stops
   with an error. What was written before that stays.

New tracks join the analysis queue when Auto Analysis is on. An import has no
Undo: **Edit › Undo** does not reverse it. Create a backup under
**Preferences → Backups** first if you want a way back.

## MP3 timing correction

Many MP3 files start with a header frame (Xing, Info or VBRI) that holds no
music. Traktor always counts that frame as playing time; rekordbox sometimes
skips it. Where they differ, every cue, loop and grid marker would land one
MP3 frame off in Traktor: about 26 ms at 44.1 kHz, 24 ms at 48 kHz.

RBXport reads the first frames of each `.mp3` file and shifts positions by
that amount: added on export, subtracted on import, never below 0.

| How the MP3 starts | Shift |
| --- | --- |
| A header frame whose format differs from the audio after it (common in FFmpeg encodes) | One frame |
| A header frame matching the audio, with a LAME tag whose checksum is valid | None |
| A header frame matching the audio, without a LAME tag or with a bad checksum | One frame |
| No header frame | None, unless the first audio frame's format differs from the rest |
| Not an `.mp3` file | None; the file is not read |

## Open questions

These defaults are unconfirmed. A test in Traktor settles each one.

| Question | Current default | How you can help |
| --- | --- | --- |
| Is the one-frame shift right for a header frame without a LAME tag or with a bad checksum? | Shift (as measured by dj-data-converter) | Set a hot cue on a sharp transient in such an MP3, export, and see whether Traktor shows it on the transient or about 26 ms off. |
| Which colour is each Traktor colour number 1–7? | The table above | Give seven tracks one colour each in Traktor, quit it, and compare the `COLOR` values in `collection.nml`. |
| What does Traktor's **Import another Collection** do with tracks it already has? | Both export routes are offered | Import an exported file and check whether cues and tags changed. |
| Should exported beat grids be locked? | Locked | Say whether you want Traktor to re-analyse grids. |
| Should a write replace Traktor's cues and grid, or only fill what Traktor lacks? | RBXport takes the hot cue slots it fills and replaces the grid when it has one | Say which you prefer. |
| Should Traktor beat grids be imported? | Not imported | Say whether you need them. |
