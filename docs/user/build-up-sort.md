# Sort by build-up

[Documentation](../README.md) · [How it works](../reference/build-up-sort.md)

Click the **Preview** column header in the browser to order a list by how
much of each track is build-up: the part before the beat starts. RBXport
finds the start of the beat in the track's RGB waveforms and its BPM.
rekordbox does not sort its Preview column; this order is RBXport's own.

## Click the Preview header

| Click | Order |
| --- | --- |
| First | Tracks without a beat at the top, the calmest first. Then the longest build-up down to the shortest; of two build-ups that are the same whole percent of their track, the thinner one comes first. Tracks that are not analysed are at the bottom. |
| Second | The same order reversed. |
| Third | The list's own order again, as for every other column. |

The order is by the build-up's share of the track, not by its length in
seconds: it follows where the beat starts on the track's Preview waveform.
On the first click, a 2-minute track whose beat starts at 60 seconds (half
the track) comes before a 9-minute track whose beat starts at 90 seconds (a
sixth of the track).

Hover the header for the rule in short: the build-up is the part before the
beat starts, and tracks without a beat come first.

## What build-up and beat mean here

| Term | Meaning in this sort |
| --- | --- |
| Beat | A kick or another low, punchy sound that repeats on the track's tempo, keeps going for about eight seconds, and is at least half as loud as the loud part of the track. |
| Build-up | Everything before the beat starts. An intro of pads, vocals, effects or a quiet beat counts as build-up, however long it is. |
| No beat | The track has an RGB waveform, but no stretch of it has a beat that holds. The whole track counts as build-up, so it comes first on the first click. Of these, the calmest track is the one whose loudest stretches are the thinnest and least red. |
| Not analysed | The track has no RGB overview to read: it has no analysis, or its `.EXT` analysis file holds no RGB overview. |

In the RGB waveform, red is the low band (bass and kick), green the mids and
blue the highs. RBXport reads two of the track's RGB waveforms:

- **The detail waveform**, the full-resolution one rekordbox scrolls through
  a track, with 150 points a second. RBXport takes its height times its red
  and checks, in four-second stretches starting every half second, whether
  that pattern repeats on the beat grid of the track's BPM: one, two or four
  beats apart.
- **The overview**, the 1,200 columns the Preview column draws in **RGB**.
  It tells how loud each moment is against the track itself: the level the
  loudest tenth of the track reaches is full strength, and a moment counts
  as loud at half of that or more.

The beat starts at the first moment that repeats on the beat and is loud,
if it keeps doing both for most of the eight seconds after it. A track with
a beat from its first second has a build-up of zero or close to it.

The order always comes from the RGB waveforms, whichever **Waveform color**
the list is drawn in. With 3Band or BLUE a track can show a waveform and
still count as not analysed here, because those colors are drawn from other
analysis data.

### Tracks without a detail waveform

Some analyses hold an RGB overview but no RGB detail waveform, and some
tracks have no BPM. For those, RBXport falls back to the earlier,
overview-only rule:

- The **drop** is the first place where the overview, weighed by height
  times its share of red and averaged over four seconds, holds at four
  fifths of full strength for four seconds.
- If full strength stays below one fifth of the scale, the track has **no
  drop** and sorts with the tracks without a beat.
- A thin or mostly green or blue intro counts as build-up under this rule,
  even with a kick in it.

## Why a track can land somewhere unexpected

The position is a heuristic. RBXport does not listen to the track: it reads
the RGB waveforms and the BPM from the analysis. Switch the Preview column to
RGB and compare when an order surprises you.

| What it cannot know | What that does to the order |
| --- | --- |
| Whether the red is a kick | Anything low that repeats on the beat counts: a bass line that pulses with the beat can count as the start of the beat. |
| A beat without low end | The rule follows the red, low band. A groove of hi-hats, claps or mid-range sounds with no kick or bass is not seen, and the track can come out as having no beat. |
| A sparse kick at a slow tempo | A kick on only one beat in four is looked for only at 120 BPM and faster. Slower than that it may not be found, so the beat starts later or not at all. |
| A wrong BPM | RBXport uses the BPM rekordbox analysed. If rekordbox has a track at half its real tempo, RBXport looks for repeats two and four beats apart instead of one, two and four (eight beats apart only at 240 real BPM or faster), and a steady kick can go unseen: the track then counts as having no beat. |
| Song structure | It knows no phrases, breakdowns or vocals. It finds the first stretch with a beat that holds, not the moment that sounds like the drop. A beat that stops again within a few seconds does not count; a bigger drop after a later breakdown is not looked for. |
| How loud "loud" is for you | Loud is relative to the track's own loudest tenth. A beat at less than half that level is build-up; a beat at half of it or more is where the build-up ends. |
| The exact second | The beat is checked in four-second stretches, and a stretch that holds only the first half second of the beat can already count, so the start can sit up to about four seconds before the point you hear. One overview column of a long track also covers more time than one of a short track. |

A track without a beat is listed before the longest build-ups on purpose:
the whole track is build-up.

## The first sort, and later ones

1. The first time you sort by Preview, RBXport reads the RGB overview and
   the RGB detail waveform of every track in the library from its `.EXT`
   analysis file, once. The list appears when that reading is done; there
   is no progress display for it.
2. RBXport keeps what it found in a file of its own, `buildup.json`, in its
   data folder.
3. Later sorts in the same session use what it found without reading
   anything.
4. After a restart, or after RBXport reads the library again, the first
   sort checks each analysis file's date and size and the track's length
   and BPM, and reads only the tracks where one of them changed.

After an update from a version with an earlier rule, the first sort reads
every track again: outcomes kept under an earlier rule are discarded. You
do not need to analyse any track again for the new order. That first sort
reads the larger detail waveform of every track, so it takes longer than
before on a large library or a network share.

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

A change in the track's length or BPM has the same effect, because the rule
measures the overview's four seconds against that length and the beat grid
against that BPM.

## Correct a drop by hand

The rule is a heuristic, so it gets some tracks wrong. You can correct a
track yourself: say whether it has a drop and where. Open the track's
**Show information** panel; the three elements are at the foot of its Info
tab:

| Element | What it does |
| --- | --- |
| **Track has drop** (checkbox) | Checked when the track has a drop, unchecked when it has none. It shows what the rule found until you change it. |
| **Drops at** (time field) | The time of the drop, as `mm:ss.x`, the same format RBXport shows times in elsewhere; `x` is tenths of a second. It shows the time the rule found until you change it. It is empty when the track has no drop. |
| **Reset to auto** (button) | Removes your correction, so the values the rule found show again. It is only available when the track has a correction. |

A track that is not analysed starts unchecked with an empty field. You can
still correct it.

### Change a track

1. Open **Show information** for the track.
2. To say the track has a drop, check **Track has drop**. If RBXport knows
   a time for the track (the one the rule found, or one you set before), the
   correction is saved with that time at once. Otherwise nothing is saved
   until you type a valid time in **Drops at**. The field only accepts input
   while the box is checked; unchecked, it is greyed out.
   To change the time, type it and press Enter or leave the field; Escape
   discards what you typed.
3. To say the track has no drop, uncheck **Track has drop**. The correction
   is saved at once.
4. To go back to the rule's result, click **Reset to auto**.

For a track with a correction, the panel shows your values, not the rule's.

### Invalid times

A time is invalid when it cannot be read as `mm:ss.x` (the tenths digit may
be left out; the seconds stay below 60, so a negative time cannot be typed)
or is after the end of the track. RBXport does not save it: the field is
marked as invalid, a hover text says why, and the previous value stays.

### Which tracks you can correct

| Track | Correction |
| --- | --- |
| In the collection, with a length | Yes. |
| In the collection, without a length | No. A share of the track cannot be worked out. |
| A loose file in an Explorer folder | No. The panel is greyed out; hover it for the reason. |
| On a device | No. The panel is greyed out; hover it for the reason. RBXport cannot tell a device track from a collection track by its id, so it does not even ask. |

### How the Preview sort uses a correction

The Preview sort ranks a track by your correction before it looks at the
rule's result. After you save or reset a correction, the order updates by
itself, without restarting RBXport and without reading any analysis file
again.

| Your correction | Where the track sorts |
| --- | --- |
| No drop | With the tracks without a beat, as the rule would put them. Its place among them follows the rule's own reading of the track; with none, it counts as the calmest. |
| A drop at a time | As a build-up of that time's share of the track length, rounded to a whole percent like every other drop. A time at the very end counts as 99.9 percent. Of two tracks at the same whole percent, the thinner intro comes first, as for every drop; the thickness is the rule's own reading of the track, or 0 when the rule has none. |
| Reset | The rule's result again. |

The sort follows the correction for a track that is not analysed too: it
leaves the bottom of the list and ranks where you put it.

### Where your corrections are kept

RBXport keeps them in a file of its own, `drop-overrides.json`, in its data
folder (see the [folder table](#the-first-sort-and-later-ones)). Your
corrections stay when a track is analysed again or the library is read
again, until you reset them. They are only a note for the sort: **the
rekordbox database is never touched**, so rekordbox sees nothing of them.
If RBXport cannot write the file, a note under the panel says the
correction holds only until you close the app. The note stays until the
correction is saved. If the file is damaged or
from another version, RBXport ignores it, the tracks go back to the rule's
result, and it first copies the file to `drop-overrides.json.bak` in the
same folder. If the file exists but cannot be read, RBXport does not write
over it: your changes hold until you close the app, with the same note.

## Explorer folders and devices

- **Explorer folder:** tracks that are in the collection sort by their
  build-up. Files that are not in the collection sort with the tracks that
  are not analysed. The first sort from a folder reads the whole library's
  waveforms, not only the folder's.
- **Device:** RBXport does not know the build-up of a track on a device, so
  the header does not sort. The first click shows the list in reverse order,
  the second in its own order.
