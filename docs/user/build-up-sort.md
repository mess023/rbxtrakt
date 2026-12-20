# Sort by build-up

[Documentation](../README.md) · [How it works](../reference/build-up-sort.md)

Click the **Preview** column header in the browser to order a list by how
long each track builds up before its first drop. RBXport finds the drop in
the RGB overview waveform: the place where the waveform turns thick and red.
rekordbox does not sort its Preview column; this order is RBXport's own.

## Click the Preview header

| Click | Order |
| --- | --- |
| First | Tracks without a drop at the top, the calmest first. Then the longest build-up down to the shortest; of two build-ups with the same length in whole seconds, the thinner one comes first. Tracks that are not analysed are at the bottom. |
| Second | The same order reversed. |
| Third | The list's own order again, as for every other column. |

The order is by the build-up's length in seconds, not by its share of the
track. On the first click, a 9-minute track with its drop at 90 seconds
comes before a 2-minute track with its drop at 60 seconds, although the
first one's drop sits further left on its waveform.

Hover the header for the rule in short: the build-up is the part before the
drop, the drop is where the waveform turns thick and red, and tracks without
a drop come first, the calmest first, then the longest build-ups.

## What build-up and drop mean here

| Term | Meaning in this sort |
| --- | --- |
| Drop | The first place where the RGB waveform is thick and red and stays so for about four seconds. |
| Build-up | Everything before the drop. A thin or mostly green or blue intro counts as build-up, even with a kick in it. |
| No drop | The track has an RGB waveform, but it never becomes thick and red enough to count. Of these, the calmest track is the one whose loudest stretches are the thinnest and least red. |
| Not analysed | The track has no RGB overview to read: it has no analysis, or its `.EXT` analysis file holds no RGB overview. |

In the RGB waveform, red is the low band (bass and kick), green the mids and
blue the highs. RBXport weighs each column by its height times its share of
red: a full-height, pure red column counts fully, a thin or green one hardly
at all. It averages that over four seconds and measures it against the
track itself:

- **Full strength** is the level the loudest tenth of the track reaches.
- If full strength stays below one fifth of the scale, the track has **no
  drop**.
- Otherwise the **drop** is the first place where the average holds at four
  fifths of full strength for four seconds.

A track that is thick and red from its first second has a build-up of about
one second, not zero: the four-second average needs a moment to rise.

The order always comes from the RGB overview, whichever **Waveform color**
the list is drawn in. With 3Band or BLUE a track can show a waveform and
still count as not analysed here, because those colors are drawn from other
analysis data.

## Why a track can land somewhere unexpected

The position is a heuristic. RBXport does not listen to the track: it reads
the RGB overview waveform, the same 1,200 columns the Preview column draws
in **RGB** for a track of any length. Switch the column to RGB and compare
when an order surprises you.

| What it cannot know | What that does to the order |
| --- | --- |
| Whether the red is a kick | A sub-bass, a bass line or a low rumble is as red as a kick. A thick, red intro without a kick can count as the drop. |
| Song structure | It knows no beats, phrases, breakdowns or vocals. It finds the first thick, red stretch, not the moment that sounds like the drop. A bigger drop after a later breakdown is not looked for. |
| How thick "full" is for you | Full strength is relative to the track's own loudest tenth. An intro at four fifths of the main part or more is not a build-up; it is the drop. |
| Short moments | The level has to hold for about four seconds. If no stretch holds that long, the first moment that reaches it counts as the drop. |
| Calm, thick tracks | A waveform that stays green or blue never turns red enough, so a track with a steady, mid-heavy groove can come out as having no drop. |
| The exact second | The level is averaged over four seconds and one column of a long track covers more time than one of a short track, so the drop can sit a second or two from the point you hear. |

A track with no drop is listed with the longest build-ups on purpose: both
are tracks that keep you waiting for the bass.

## The first sort, and later ones

1. The first time you sort by Preview, RBXport reads the RGB overview of
   every track in the library from its `.EXT` analysis file, once. The list
   appears when that reading is done; there is no progress display for it.
2. RBXport keeps what it found in a file of its own, `buildup.json`, in its
   data folder.
3. Later sorts in the same session use what it found without reading
   anything.
4. After a restart, or after RBXport reads the library again, the first
   sort checks each analysis file's date and size and the track's length,
   and reads only the tracks where one of them changed.

After an update from a version with the earlier, bass-only rule, the first
sort reads every track again: outcomes kept under that rule are discarded.

`buildup.json` holds nothing that cannot be read again. If it is missing or
damaged, RBXport starts a new one on the next sort.

| System | Folder |
| --- | --- |
| Windows | `%APPDATA%\rbxport` |
| macOS | `~/Library/Application Support/rbxport` |
| Linux | `${XDG_DATA_HOME:-$HOME/.local/share}/rbxport` |

## After a track is analysed again

A new analysis replaces the track's analysis files, so the outcome RBXport
kept for it no longer counts and the track is read again.

- **Analysed in RBXport:** the track's place in the order follows the new
  analysis once the analysis run is over and RBXport has read the library
  again. Until then a list you already sorted by Preview keeps the order it
  had.
- **Analysed in rekordbox:** RBXport picks the new analysis up the next time
  it reads the library, for example when it starts.

A change in the track's length has the same effect, because the heuristic
measures its four seconds against that length.

## Explorer folders and devices

- **Explorer folder:** tracks that are in the collection sort by their
  build-up. Files that are not in the collection sort with the tracks that
  are not analysed. The first sort from a folder reads the whole library's
  overviews, not only the folder's.
- **Device:** RBXport does not know the build-up of a track on a device, so
  the header does not sort. The first click shows the list in reverse order,
  the second in its own order.
