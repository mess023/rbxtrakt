# Sort by build-up

[Documentation](../README.md) · [How it works](../reference/build-up-sort.md)

Click the **Preview** column header in the browser to order a list by how
long each track builds up before its first drop. A thin line on each row's
waveform shows where RBXport found that drop, so you can check its choice
against the waveform. rekordbox does not sort its Preview column; this order
is RBXport's own.

## Click the Preview header

| Click | Order |
| --- | --- |
| First | Tracks without a drop at the top, then the longest build-up down to the shortest. Tracks that are not analysed are at the bottom. |
| Second | The same order reversed: tracks that are not analysed, then the shortest build-up up to the longest, then tracks without a drop. |
| Third | The list's own order again, as for every other column. |

The order is by the build-up's length in seconds, not by its share of the
track. On the first click, a 9-minute track with its drop at 90 seconds
comes before a 2-minute track with its drop at 60 seconds, although the
first one's line sits further left on its waveform.

Hover the header to read the rule: "Click to sort by build-up, the part
before the drop: the point where the bass reaches full strength. Tracks with
the longest build-up, and tracks without a drop, come first."

## What build-up and drop mean here

| Term | Meaning in this sort |
| --- | --- |
| Drop | The first point where the bass reaches full strength and holds it. |
| Build-up | Everything before the drop. An intro with a lighter kick counts as build-up. |
| No drop | The track has a waveform, but its bass never becomes strong enough, or never holds long enough, to count. |
| Not analysed | The track has no three-band waveform to read: it has no analysis, or its analysis files hold no three-band overview. |

Full strength is measured against the track itself. RBXport takes the bass
level the track reaches in its loudest stretches, and looks for the first
place where the bass comes to three quarters of that level and stays there
for most of the next eight seconds.

- A track that starts at full strength has a build-up of zero. Its line is
  at the left edge of the waveform.
- If the part before full strength is almost as strong as the part after
  it, RBXport does not call it a build-up. The build-up then ends where the
  bass begins.

## The line on the waveform

The line is thin and pink with a dark edge, and starts below the row of hot
cue badges. Hover it to read "The drop: the bass reaches full strength
here". A click on it previews the track from that point, as a click anywhere
else on the waveform does.

A row has no line when:

- the track has no drop;
- the track is not analysed, or the row shows no waveform;
- the row is a file in an Explorer folder that is not in the collection;
- the row is a track on a device.

The line always comes from the bass band of the three-band waveform,
whichever **Waveform color** the list is drawn in. With BLUE or RGB a track
can show a waveform and still count as not analysed here, because those
colors are drawn from other analysis data.

## Why a track can land somewhere unexpected

The position is a heuristic. RBXport does not listen to the track: it reads
the bass band of the three-band overview waveform, the same 1,200 columns
the Preview column draws in **3Band** for a track of any length. The line shows what it chose, so
compare it with the waveform when an order surprises you.

| What it cannot know | What that does to the order |
| --- | --- |
| Whether the bass is a kick | A sub-bass, a bass line or a low rumble counts the same as a kick. A build-up with a loud bass under it can end early. |
| Song structure | It knows no beats, phrases, breakdowns or vocals. It finds the first place the bass is at full strength, not the moment that sounds like the drop. A bigger drop after a later breakdown is not looked for. |
| How loud "full" is for you | Full strength is relative to the track's own loudest bass. An intro kick almost as strong as the main part is not a build-up; a clearly lighter one is. |
| Short moments | The bass has to hold for about eight seconds. A shorter burst is skipped, and a drop in the last seconds of a track is not found. |
| Quiet or sparse bass | A track whose bass stays low all the way through, or is strong for only a small part of its length, can come out as having no drop. |
| The exact second | The bass level is averaged over two seconds and one column of a long track covers more time than one of a short track, so the line can sit a little before or after the point you hear. |

A track with no drop is listed with the longest build-ups on purpose: both
are tracks that keep you waiting for the bass.

## The first sort, and later ones

1. The first time you sort by Preview, RBXport reads the overview of every
   track in the library from its analysis file, once. The list appears when
   that reading is done; there is no progress display for it.
2. RBXport keeps what it found in a file of its own, `buildup.json`, in its
   data folder.
3. Later sorts in the same session use what it found without reading
   anything.
4. After a restart, or after RBXport reads the library again, the first
   sort checks each analysis file's date and size and the track's length,
   and reads only the tracks where one of them changed.

Showing the Preview column without sorting by it reads only the rows on
screen.

`buildup.json` holds nothing that cannot be read again. If it is missing or
damaged, RBXport starts a new one on the next sort.

| System | Folder |
| --- | --- |
| Windows | `%APPDATA%\rbxport` |
| macOS | `~/Library/Application Support/rbxport` |
| Linux | `${XDG_DATA_HOME:-$HOME/.local/share}/rbxport` |

## After a track is analysed again

A new analysis replaces the track's analysis file, so the outcome RBXport
kept for it no longer counts and the track is read again.

- **Analysed in RBXport:** the line and the track's place in the order
  follow the new analysis once the analysis run is over and RBXport has read
  the library again. Until then a list you already sorted by Preview keeps
  the order and the lines it had.
- **Analysed in rekordbox:** RBXport picks the new analysis up the next time
  it reads the library, for example when it starts.

A change in the track's length has the same effect, because the heuristic
measures its eight seconds against that length.

## Explorer folders and devices

- **Explorer folder:** tracks that are in the collection sort by their
  build-up. Files that are not in the collection sort with the tracks that
  are not analysed and have no line. The first sort from a folder reads the
  whole library's overviews, not only the folder's.
- **Device:** RBXport does not know the build-up of a track on a device, so
  there are no lines and the header does not sort. The first click shows the
  list in reverse order, the second in its own order.
