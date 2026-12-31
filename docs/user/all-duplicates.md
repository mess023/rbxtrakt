# All Duplicates

[Documentation](../README.md) · [How it works](../reference/all-duplicates.md)

Choose **File › All Duplicates…** to list every group of duplicate tracks
in the collection, the best copy of each group first. Tick the copies you
do not want and delete them: their playlists and cues go to the copy that
stays, the tracks leave the collection and their files are deleted from the
disk. rekordbox has no such screen; it is RBXport's own.

> **Warning:** **DELETE SELECTED PERMANENTLY** deletes files for good. They
> do not go to the Recycle Bin or Trash, and there is no undo. Check the
> ticks before you confirm.
>
> **Connect every drive that holds your music before you use this screen.**
> A track whose file is not found is listed as **Missing**, ranks last in
> its group and is ticked by **select all lowest quality**. Deleting it
> removes the track from the collection, even when the file is only on a
> drive that is not connected right now. Its playlists and cues go to the
> copy that stays; its beat grid and everything else about it do not.

The app's window and menus show the name rbxtrakt. This documentation calls
it RBXport on every page.

## Open the screen

1. Choose **File › All Duplicates…**. The item is directly below **Display
   All Duplicated Files**.
2. The list appears. It is made from what the library already knows about
   each track; the only things read from the disk are whether each file is
   there and how large it is.

The screen also opens while the library is read-only. You can look and
tick, but not delete; see [when the button is
disabled](#when-the-button-is-disabled).

The list is read again when the library changes and after a delete. With
nothing to list, the screen says **No duplicates.**

| After the list is read again | Ticks |
| --- | --- |
| The track is still listed and the best copy of its group is the same | The tick stays. |
| The track is no longer listed | The tick is gone. |
| The group has another best copy now, for example because a drive was connected, an analysis finished or a better copy was imported | Every tick in that group is dropped. Tick again. |

## What counts as a duplicate

Tracks are duplicates here when all three are true:

| Rule | Detail |
| --- | --- |
| Same title | Capitals, accents, punctuation and symbols make no difference: "Song (Remix)" and "Song Remix" are the same title. Spaces do count: "Song-Remix" is another title. |
| Same artist | Capitals, accents, punctuation and symbols make no difference. Two tracks without an artist count as the same artist. |
| Lengths less than 3 seconds apart | The library keeps lengths in whole seconds, so the difference is 0, 1 or 2 seconds. |

The length rule keeps two versions with the same title apart. An invented
example, four tracks titled "Night Drive" by "Test Artist":

| Length | Group |
| --- | --- |
| 05:00 | A |
| 05:02 | A |
| 07:00 | B, an extended mix |
| 07:01 | B |

An Extended Mix and an Original Mix with the same title are never in one
group, because they are far more than 3 seconds apart.

Three more things to know:

- **The rule holds for every two tracks of a group.** Of three tracks of
  05:00, 05:02 and 05:04, the first two are a group. The third is 4 seconds
  from the first, so it is not in it. A copy that is 2 seconds shorter than
  the longest copy that is there and not cut off shows **Incomplete** and
  ranks below it.
- **Some tracks are in no group.** A track without a title, or with a title
  of symbols only, and a track
  whose length the library does not know (0), are left out.
- **The audio is not compared.** Two different recordings with the same
  title, artist and length are listed as duplicates. Look at a group before
  you delete from it.

## Read the list

Each group has a header with the title and the artist, then its tracks,
**the best first**. The screen does not re-sort a group;
only a new read of the library can rank it anew.

| Column | Shows |
| --- | --- |
| Checkbox | Ticked: this track is deleted when you click **DELETE SELECTED PERMANENTLY**. |
| **Format** | `MP3`, `M4A`, `FLAC`, `WAV` or `AIFF`. For another kind of file, its extension in capitals. |
| **Quality** | For a lossless file, the bit depth and the sample rate: `24-bit / 96 kHz`. For a lossy file, the bitrate: `320 kbps`. A part the library does not know is left out. |
| **Duration** | The length, as `mm:ss`. |
| **Size** | The file size the library has on record, in MB or GB. |
| **Path** | Where the file is. Hover it for the whole path. |

Hover the **Format** and **Quality** headers for these terms:

| Term | Meaning |
| --- | --- |
| Lossless | The file keeps all of the audio: FLAC, WAV and AIFF. |
| Lossy | The file leaves part of the audio out to be smaller: MP3 and M4A. |
| Bit depth | The bits in each sample. |
| Sample rate | The samples per second. |
| Bitrate | The kilobits of data per second of audio. |

A row can carry a marker at its end. Hover a marker for its meaning.

| Marker | Meaning |
| --- | --- |
| **Missing** | The file is not on the disk, or its drive is not connected. A missing copy is never listed before a copy that is there. |
| **Incomplete** | The file is there, but the track is more than 1 second shorter than the longest whole copy in its group, or the file is empty, or it is a cut-off AIFF or WAV: the file on the disk is smaller than its length says it must be, so part of its audio is missing. |
| **Exact copy** | The file is identical, byte for byte, to another file in this group. This marker only appears after you click **select all lowest quality**. |

The foot of the screen counts what is listed and what is ticked, for
example `12 groups, 27 tracks` and `15 ticked (1.2 GB)`. That size adds up
the sizes the library has on record. The size in the confirmation is
measured on the disk, so the two can differ.

## The quality order

Inside a group the tracks are ranked by these rules. A rule only decides
when all the rules above it are a draw.

1. **Complete** comes before incomplete. A copy is complete when its file
   is on the disk and not empty, it is not a cut-off AIFF or WAV, and it is not more than
   1 second shorter than the longest whole copy in the group. A whole copy
   is one whose file is on the disk and not cut off.
2. **Lossless** (FLAC, WAV, AIFF) comes before lossy (MP3, M4A).
3. **Higher bit depth** comes first. Lossless files only.
4. **Higher sample rate** comes first. Lossless files only.
5. **Uncompressed** (WAV, AIFF) comes before FLAC.
6. **AIFF** comes before WAV.
7. **Higher bitrate** comes first. Lossy files only.
8. **Larger file** comes first.

If two copies are a draw on all eight, the one that comes first in the
library's own row order is listed first.

Copies that are not complete are ranked too, in this order: first the
copies whose file is on the disk, then the copies whose file is missing.
Among missing copies, the ones that are long enough and not cut off
according to the library's own records come first. Rules 2 to 8 decide the
rest.

| Case | Outcome |
| --- | --- |
| A complete MP3 and a cut-off AIFF | The MP3 is first: rule 1 decides before rule 2. |
| A 24-bit FLAC and a 16-bit WAV | The FLAC is first: rule 3 decides before rule 5. |
| A copy whose file is missing | Never complete. It comes after every copy whose file is there. |
| A longer copy that is missing or cut off | It does not make the other copies **Incomplete**. They are measured against the longest copy that is there and not cut off. |
| No file of the group is there | The copies are still ranked, by what the library has on record. |
| An AIFF or WAV without a bit depth, sample rate or bitrate in the library | Never called cut off, unless the file is empty: there is nothing to measure its size against. |
| An M4A | Always counts as lossy, whatever is in it. |

## select all lowest quality

The button does two things, in this order:

1. **It ticks.** In every group it ticks every track except the first one,
   the best. Ticks you made by hand are replaced.
2. **It compares files.** In the background it reads the files of each
   group in which two or more files on the disk have the same size on
   record, one group at a time. The screen shows `Comparing files 3 of 8…`
   while it runs. Files that are identical, byte for byte, get the **Exact
   copy** marker.

The comparison never changes a tick. Exact copies are normally a draw on
all eight rules, so the library's row order decides and the upper one is
listed first.

| The exact copies are | Ticks |
| --- | --- |
| The best copies of their group | The top one stays unticked, the others are ticked. |
| Below a better copy in their group | All of them are ticked; the better copy stays unticked. |

Files are compared only when you click this button. Opening the screen
reads no file.

| Situation | What happens |
| --- | --- |
| You close the screen | The comparison stops. |
| A comparison fails | Nothing is marked for that group. Click the button again to try again. |
| A group was already compared | It is not read again while the screen stays open, unless its tracks changed. |
| The list is empty, or a delete is running | The button is disabled. |

## DELETE SELECTED PERMANENTLY

1. Tick the tracks to delete, by hand or with **select all lowest
   quality**.
2. Click **DELETE SELECTED PERMANENTLY**, the red button at the foot of the
   screen.
3. Read the one confirmation, for example **Delete 37 tracks permanently
   (1.8 GB)?**, and choose **Delete** or **Cancel**.
4. The screen shows `Deleting 100 of 137…` while it works.
5. A message says what was deleted and what was not; see
   [afterwards](#afterwards).

### The confirmation

| Part | Meaning |
| --- | --- |
| The number of tracks | The ticked tracks that are still in the collection. |
| The size | The disk space of the files that will be deleted, measured on the disk at that moment. |
| "Playlists and cues move to the copy that stays, where it has room for them." | Shown when at least one ticked track has a copy in its group that you did not tick. See [playlists and cues](#playlists-and-cues-go-to-the-copy-that-stays). |
| "Where every copy in a group is ticked, no copy stays and its playlists and cues are lost." | A warning, shown when you ticked every copy of at least one group. |
| "… files stay on the disk because another track in the collection still uses them. They are not counted in the size." | Only shown when it applies. The number includes files for which that could not be checked. |

The size is in GB with one decimal from 1 GB up (`1.8 GB`), in whole MB
below that (`512 MB`), and with one decimal below 10 MB (`0.4 MB`). 1 GB is
1,024 MB.

### What it does and does not do

| It does | It does not |
| --- | --- |
| Give the playlists and cues of each ticked track to the copy that stays. | Change a cue or a place in a playlist that the copy that stays already has. |
| Remove the ticked tracks from the collection and from every playlist. | Remove a track you did not tick. |
| Delete their audio files from the disk for good. | Move a file to the Recycle Bin or Trash. |
| Leave a file on the disk when another track in the collection still uses it, or when that cannot be checked. | Count such a file in the size. |
| Tell you afterwards which files it did not delete, and why. | Delete a folder. A folder that ends up empty stays, and so do the tracks' analysis files. |
| | Offer an undo. The removal is not a step of **Edit › Undo**, and the Undo steps from before it are gone too. |

A file is still in use when the same file is in the collection under
another track that you did not tick. That also holds when the other track
reaches the file through another folder path, such as a mapped drive
letter beside its network path. That track keeps its file: the ticked
track leaves the collection, the file stays, and the message afterwards
names it.

A ticked track whose file is **Missing** leaves the collection as well.
There is no file to delete, so it adds nothing to the size, and the
message afterwards lists it as already gone.

### Playlists and cues go to the copy that stays

The copy that stays is the first track of the group that you did not tick:
the best one left. It takes over what it has room for, before the ticked
copies are deleted.

| From the ticked copy | Goes to the copy that stays |
| --- | --- |
| A place in a playlist | When that copy is not in the playlist yet. It takes the same place in the order. |
| A hot cue | When that pad is empty there. |
| A memory cue | When there is no memory cue within 50 ms of it there, up to ten memory cues and memory loops in all. |
| A loop | A hot cue loop goes by its pad and a memory loop by the rule above, but then both ends must be within 50 ms of a loop that is there to count as the same one. |

A cue goes over whole, with its loop, colour and comment. If you delete
several copies of one group, the one highest in the list goes first: its
place and its cues win.

> **Cue times are copied as they are.** They are not matched to the audio. If
> the copy that stays starts a little later or earlier than the deleted one,
> for example because it has more silence at the start, the cues that came
> over are off by that much. Check them after the delete.

This is not handed over and is gone with the deleted copy:

| Not handed over | Detail |
| --- | --- |
| My Tag, rating, colour, comment | The copy that stays keeps its own. This is the track's colour and comment, not a cue's. |
| Play count and history | Plays of the deleted copy are not added to the copy that stays. |
| Beat grid | The copy that stays keeps its own. |
| Cues on an occupied pad | The hot cue that is there stays. |
| Memory cues within 50 ms of one that is there | They count as the same cue. |
| Memory cues above ten | Taken in track order, so the last ones are left out. |
| Cues past the end | A cue that starts past the end of the copy that stays is left out. A loop that only ends past it is cut to the end. |
| Everything of a group with all copies ticked | No copy stays to take it over. The confirmation warns you. |

Intelligent playlists are filled by their rules, so nothing is handed over
there.

### Afterwards

The status line says how many tracks left the collection and how many
files were deleted, for example `Removed 37 tracks from the collection and
deleted 36 files. 1 file was not deleted.`

If any file was not deleted, a message box titled **All Duplicates** lists
each one with the reason:

| Reason | Meaning |
| --- | --- |
| Another track in the collection still uses this file, so it was kept. | See above. |
| It could not be checked whether another track in the collection uses this file, so it was kept. | The file, or a path that may be the same file, could not be opened to compare them. |
| The file is in use, so it could not be deleted. | Another program has the file open. |
| The file was already gone. | The track left the collection; there was no file to delete. |
| Access to the file was denied. | Your account may not delete the file. |
| Access was denied: the file is read-only. | RBXport does not delete a read-only file on Windows. |
| This is a folder or a link, not a regular file, so it was kept. | Only regular files are deleted. |
| The collection could not be read to check that no other track uses this file, so it was kept. | Nothing is deleted without that check. |

When every file was deleted there is no message box, only the status line.

The delete stops with an error if the copy that should stay is no longer in
the collection, for example because it was removed while the confirmation was
open. The batch of up to 100 tracks it was working on is then left as it was:
no track of it is removed and no file of it is deleted.

If you close the screen while a delete is running, it stops after the
batch of 100 tracks it is working on. What was deleted stays deleted, and
the status line starts with `Stopped: removed`.

### When the button is disabled

Hover the disabled button for the reason.

| When | Hover text |
| --- | --- |
| The library is read-only, for example because rekordbox is running or **Library Protection** is on | The library is read-only, so nothing can be deleted. |
| A delete is being confirmed or is running | A delete is already running. |
| No track is ticked | Tick at least one track first. |

A click that lands while a newly read list is not drawn yet does nothing.
Click again once the list has settled.

## All Duplicates and the Duplicated File Manager

**File › Display All Duplicated Files** still opens the Duplicated File
Manager. It is unchanged and works as before. The two screens differ:

| | Duplicated File Manager | All Duplicates |
| --- | --- | --- |
| Menu item | **File › Display All Duplicated Files** | **File › All Duplicates…** |
| A duplicate is | The same title and artist | The same title and artist, and lengths less than 3 seconds apart |
| Groups listed | The first 100 | Every group |
| Order in a group | Not ranked | Best first, by the quality order |
| Action | **Merge**: one copy stays as the representative, the others leave the collection | **DELETE SELECTED PERMANENTLY**: the ticked tracks leave the collection |
| Playlists of the copies that go | The representative is added at the end, unless it is already there | The copy that stays takes their place |
| Cues of the copies that go | Not handed over | Go to the copy that stays |
| Music files | Stay on the disk | Deleted for good |
| Undo | **Edit › Undo** puts the copies back | None |

To remove single tracks with their files from a track list instead, see
[Can I remove a track and delete its file from the
disk?](faq.md#can-i-remove-a-track-and-delete-its-file-from-the-disk) in the
FAQ. That command differs in one way: it also removes every other track
that uses the same file. All Duplicates removes only the tracks you ticked.
