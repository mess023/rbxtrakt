# Queue

[Documentation](../README.md)

Line up tracks to play next on PLAYER 1. With **Play Queue** on, the end of
a track loads and plays the next track from the queue. With **AutoMix** on,
the next track is mixed in on the other player instead. The queue is
RBXport's own; rekordbox has no such panel.

## Open the panel

Click **Queue** at the top of the icon column on the right of the browser,
above My Tag. The Queue panel takes the place My Tag and Information use:
opening one of the three closes the other two. Closing the panel keeps the
queue.

Drag the left edge of the panel to make it wider or narrower. To see more of
the queue at once, give it [a window of its own](#a-window-of-its-own).

## Fill and arrange the queue

| To | Do |
| --- | --- |
| Add tracks | Right-click a track in a track list and choose **Add To Queue**: every selected track goes at the end, in list order, also while the panel is closed. |
| Add tracks at a place | Drag them in from a track list. They land before the row under the pointer, or after it on its lower half; dropped below the rows, they go at the end. |
| Reorder | Drag queue rows up or down. A drag on a selected row moves the whole selection. |
| Sort | Click a column heading; see [Columns and sorting](#columns-and-sorting). |
| Shuffle | Click **Shuffle** at the top of the panel. The rows that have not been played get a random order; played rows stay where they are. Undo does not bring the old order back. |
| Select | Click a row; Ctrl-click (⌘-click on macOS) adds or removes one; Shift-click selects a range. Up and Down move the selection one row. |
| Remove | Press Delete or Backspace, or choose **Remove from queue** in the right-click menu. Nothing asks for confirmation: the queue is not library data. |
| Delete the file | Choose **Remove from Collection and Delete File** in the right-click menu; see [Delete a track from the queue](#delete-a-track-from-the-queue). |
| Play a row now | Double-click it, select it and press Enter, or drag it onto PLAYER 1. With AutoMix on, see [When you step in](#when-you-step-in). |

The same track can be in the queue more than once.

The queue holds at most 1,000 tracks. If not every track fits, only the first
tracks that do are added, in list order, and a note says how many were not.

## Columns and sorting

The queue has the same columns as the track list, among them Preview, Artwork,
BPM, Key, Rating and My Tag. It opens with title, artist, BPM, key and rating.
Its layout is its own: a change here does not touch the track list, and the
other way around. The panel and the Queue window share one layout.

| To | Do |
| --- | --- |
| Show or hide a column | Right-click a heading and choose the column. |
| Move a column | Drag its heading. |
| Make a column wider or narrower | Drag the right edge of its heading, or double-click that edge for its standard width. |
| Change a rating | Click the stars in the Rating column. This is the one thing you can edit here, and only for tracks in the collection. |

The first column, **#**, is the place in the queue.

The rows show the tracks as they are in the collection now, so a rating or a
key you change elsewhere changes here too. A track that is not in the
collection, or no longer is, keeps the data it had when it was queued.

A click on a heading puts the queue itself in that order, and the tracks play
in it. A second click reverses it.

- Only the unplayed rows are sorted. Played rows stay where they are.
- The arrow in the heading shows the order the queue is in. It goes away when
  you drag a row to another place, shuffle, or add tracks. The queue does not
  sort itself again.
- You can still drag rows afterwards.
- There is no way back to the order from before, and Undo does not bring it
  back either.

## A window of its own

Click the button with the arrow at the top right of the panel, **Open the
queue in its own window**. The Queue moves to a window of its own and the
panel in the main window closes. You can put that window anywhere, also on
another screen.

Everything works there as it does in the panel:

| To | Do |
| --- | --- |
| Add tracks | Drag them from a track list in the main window into the Queue window. They land at the line shown. |
| Play a row | Double-click it, or drag it onto PLAYER 1 in the main window. |
| Keep the window in sight | Click the pin, **Keep the window on top**. The window then stays above every other one, also those of other programs. It is off until you switch it on. |
| Bring the window to the front | Click **Queue** in the icon column of the main window. |
| Put the Queue back in the main window | Close the window, or click the button with the arrow again. |

Messages show in the status bar of the main window. **Remove from Collection
and Delete File** brings the main window to the front, because it asks its
question there. A pinned Queue window lets go of its pin until you answer, so
it does not cover the question.

If the window cannot be opened, the panel stays in the main window and the
status bar says why.

## Delete a track from the queue

**Remove from Collection and Delete File** in the right-click menu does the
same as in a track list: it removes the selected tracks from the collection and
deletes their files from the disk for good. It asks first. Once you confirm:

- Every row of those tracks leaves the queue, repeats included. So do other
  tracks in the collection that use the same file.
- A player that holds one of them stops at once and is emptied.
- If no other player is playing then, the next unplayed row below it starts on
  PLAYER 1, with or without Play Queue. If there is none below it, the first
  unplayed row starts. If there is none at all, the music stops.
- In FULL BROWSER the music stops: there is no player to start the next row on.
- During an AutoMix mix the other player plays on, at full volume.

The entry is unavailable for tracks that are not in the collection and while
the library is read-only.

## Keep this flow going

Switch on **Keep this flow going** under the heading of the panel to have the
queue fill itself. While a player plays and fewer than 5 rows are unplayed,
RBXport adds 3 tracks from your collection at the end. It does so again each
time fewer than 5 are left, until you stop the music or switch it off.

A new track has to fit the last 6 tracks in the queue, played or not. For the
key only the track right before it counts:

| Looks at | A track fits when |
| --- | --- |
| Genre | Its genre is that of one of the 6. |
| BPM | It is within 5% of the average BPM of the 6. At 126 BPM that is 120 to 132. |
| Key | It mixes with the key of the track before it: the first with the last track in the queue, the second with the first, the third with the second. |

These keys mix, in Camelot codes and for a track in 8A or 8B:

| After | Same | One step | Two steps up | Relative and its neighbors | Same root |
| --- | --- | --- | --- | --- | --- |
| 8A (A minor) | 8A | 7A, 9A | 10A | 8B, 7B, 9B | 11B (A major) |
| 8B (C major) | 8B | 7B, 9B | 10B | 8A, 7A, 9A | 5A (C minor) |

- My Tag is a preference, not a condition. Of the tracks that fit, those with
  the most My Tags in common with the 6 are added first. Tracks without a
  shared tag follow; among equals the choice is random.
- If the track before it has no key, any key fits, and tracks with a key go
  first. A track without a key is never added after one that has a key.
- If fewer than 3 tracks can follow each other in key, fewer are added.
- A genre or BPM that none of the 6 tracks has is not looked at. If they have
  neither, a track needs a My Tag in common with them.
- A track that is already in the queue or on a player is not added, and
  neither is one whose file is gone.
- With an empty queue, the tracks on the players are used instead of the
  last 6.
- If nothing fits, the status bar says so, and RBXport looks again when the
  queue changes.
- The switch only fills the queue. **Play Queue** or **AutoMix** plays it.

## Play Queue

The **Play Queue** chip sits on PLAYER 1 in the 1 PLAYER, 2 PLAYER and SIMPLE
PLAYER layouts.

| Play Queue | When the track on PLAYER 1 ends |
| --- | --- |
| On | The first unplayed row, top to bottom, loads on PLAYER 1 and plays. If no unplayed row is left, playback stops. This replaces the usual continuation with the next row of the track list. |
| Off | The usual behavior, as without a queue. |

A row that will not load is marked played too, and Play Queue moves on to the
next unplayed row. PLAYER 1 shows why the file would not open.

With Play Queue on, the next-track button on PLAYER 1 also loads the first
unplayed row, and keeps the deck playing or paused as it was. The
previous-track button still moves through the track list.

## AutoMix

With **AutoMix** on, RBXport mixes the next track into the one that plays. The
new track comes in over the last beats of the old one that still have a kick,
on the beat, while the crossfader and the tempo move over to it. How many
beats that is, is the **mix length**: 32 beats (8 bars) unless you choose
another one in the [settings](#settings).

The **AutoMix** chip sits next to Play Queue. Only one of the two can be on:
switching one on switches the other off.

| Layout | AutoMix |
| --- | --- |
| 2 PLAYER | Can be switched on. |
| 1 PLAYER, SIMPLE PLAYER | Greyed out: a mix needs two players. |
| FULL BROWSER | No chip. |

AutoMix never starts music by itself. Play a track on one player first.

### Settings

The settings are in **Preferences › AutoMix**, in the list on the left after
DJ System. Hold the pointer over a section there to read what its term means.

| Setting | What it does | Choices | Default |
| --- | --- | --- | --- |
| **Mix length** | How many beats the crossfader takes to go from the old track to the new one. The tempo moves over in twice as many beats. | 32, 64, 96 or 128 beats | 32 beats |
| **Low swap**, the switch **Swap the low band during the mix** | The new track comes in with its low band killed: its bass and kick are cut, as with the LOW button on the mixer strip. At the swap point its low band comes on and the old track's is killed until the end of the mix, so two basslines never sound together. | On or off | Off |
| **Low swap**, the slider under it | The swap point: how many beats after the start of the mix the low band goes over. Greyed out while the switch is off. | 16, 32, 64 or 96 beats | 16 beats |

The swap point always comes before the end of the mix, so the mix length
decides which swap points you can choose:

| Mix length | Swap points |
| ---: | --- |
| 32 beats | 16 |
| 64 beats | 16, 32 |
| 96 beats | 16, 32, 64 |
| 128 beats | 16, 32, 64, 96 |

- The numbers a mix length rules out are dimmed under the slider, and the
  slider stops before them.
- If you make the mix shorter than the swap point allows, the swap point goes
  down to the highest one that still fits. It does not go back up when you
  make the mix longer again.
- **Reset to defaults** in that pane puts all three back.
- On macOS a script can read and set them as the settings `automix.mixBeats`,
  `automix.lowSwap` and `automix.lowSwapBeats`; see
  [AppleScript](applescript.md).

### What happens

1. One player plays and the other is silent. AutoMix loads the first unplayed
   row of the queue on the silent player and leaves it paused on its first
   downbeat, the first beat 1 of its beat grid.
2. The old track reaches the start of its last beats with a kick, as many as
   the mix length. The new track starts there, and its queue row is marked
   played.
3. The two tracks play together for the length of the mix; see the table
   below.
4. The old player stops. AutoMix loads the next unplayed row on it, and the
   new track goes on to its own BPM.

An example with a mix length of 32 beats, from a track at 120 BPM into a
track at 128 BPM, with the crossfader at the side of the old track:

| Beat | Old track | New track | Tempo | Crossfader |
| ---: | --- | --- | ---: | --- |
| 0 | Plays | Starts on its first downbeat | 120 BPM | At the old track |
| 16 | Plays | Plays | 122 BPM | In the middle |
| 32 | Stops | Plays | 124 BPM | At the new track |
| 64 | | Plays at its own speed, pitch 0% | 128 BPM | At the new track |

A longer mix takes that much longer for each step. With 64 beats the
crossfader is in the middle at beat 32, the old track stops at beat 64, and
the new track is at its own speed at beat 128.

- **The mix is in the last beats with a kick.** AutoMix finds the last bar
  of the old track that still has a kick, and the mix ends on the bar line
  after it. An outro without a kick, a fade-out or silence comes after the mix
  and is not heard. If the kick lasts to the end of the track, the mix is in
  the last beats of the track.
- **The mix starts on a bar line.** AutoMix takes the last beat 1 in the
  old track's beat grid that still has a whole mix length of beats after it
  before the kick stops, so the bars of both tracks fall together.
- **A beat grid that stops before the track ends** is carried on to the end at
  the same tempo, so the mix is still in the last beats of the track. If its
  last beats are unevenly spaced, the mix is in the last beats of the grid
  instead.
- **The tempo starts at what the old track plays at.** If you play it 5%
  faster, the mix starts from there.
- **The crossfader starts from where you left it.** From the middle, it has
  only half the way to go, and the new track is at full volume from its first
  beat.
- **The kick is read from the waveform.** A beat has a kick when the low band
  of the waveform is at least half as high there as in the loud parts of the
  track. A bar has a kick when at least two of its beats do. A bass note on
  the beat counts as a kick too. A track without a waveform is mixed in the
  last beats of the file.
- **Master Tempo stays as you set it on each player.** With it off, the pitch
  moves along with the tempo.
- **A track at double or half the BPM** is mixed at its double or half, so 75
  BPM goes with 150 BPM. The preference **Allow BEAT/BPM SYNC with double/half
  BPM.** in Preferences › Advanced › Others switches this on and off. The mix
  length and the swap point are counted in beats of the old track.

### With the low swap on

The low swap uses the LOW kill buttons of the mixer strip, which the 2 PLAYER
layout shows, and you see them move:

| Moment | New track | Old track | On the mixer strip |
| --- | --- | --- | --- |
| The mix starts | Comes in without its low band | Plays as it did | LOW of the new track's player lights up |
| The swap point | Its low band comes on | Its low band is killed | That LOW goes out, and LOW of the old track's player lights up |
| The mix ends | Plays on | Stops | That LOW goes out too |

- **Afterwards the old track's LOW is as it was before the mix.** One that
  you had lit there before the mix is lit again when the mix ends.
- **The new track keeps its low band.** From the swap point on its LOW is out
  and stays out, also when you had it lit before the mix. AutoMix never lights
  it at the end of a mix, so the new track does not play on without its bass.
- **Also when the mix ends early,** because you move the crossfader or pause
  the new track. If the swap point has not come yet by then, the new track's
  LOW goes back to how it was before the mix.
- **MID and HIGH are never touched.**
- **No mix, no low swap.** In the cases under
  [When there is no mix](#when-there-is-no-mix) no LOW button moves.

### When there is no mix

In these cases the old track plays to its end. Then the crossfader jumps to
the other player and the new track starts there at its own speed, on its
first downbeat, or at its beginning if it has no beat grid.

| Case | Detail |
| --- | --- |
| No beat grid or no BPM | Either track is enough. Analyze your tracks before you use AutoMix. |
| Short track | The old track has no bar line with a whole mix length of beats after it, or the new track ends before the mix is over. |
| Too late | The old track is already in its last beats, one mix length from the end, when the next track is ready. If only the last beats with a kick have gone by, the mix is in the last beats of the track instead. |
| Tempos too far apart | A player would have to go slower than half speed or faster than double speed. |

A longer mix needs more of both tracks and starts earlier, so "short track"
and "too late" come up sooner with 128 beats than with 32. AutoMix does not
fall back to a shorter mix by itself.

### When you step in

What you do by hand goes first.

| You | What AutoMix does |
| --- | --- |
| Move the crossfader during a mix | It lets go of the crossfader, and the old player no longer stops at the end of the mix. Both tracks play on; the next track is loaded when one of them stops. With the low swap on, the old track's LOW goes back to how it was before the mix. The new track's LOW does so too before the swap point; after it, it stays out. |
| Change the tempo of a player during a mix | That player stays at the tempo you set. The crossfader still moves and the old player still stops. |
| Press a LOW button, or its key, during a mix with the low swap on | That LOW is yours from then on. AutoMix no longer touches it, not at the swap point and not at the end of the mix, so it stays as you left it until you press it again. The other player's LOW and the rest of the mix go on. |
| Change the mix length or the low swap before the mix starts | The mix is planned again with the new settings. If a longer mix should already have started by then, see [When there is no mix](#when-there-is-no-mix). |
| Change the mix length or the low swap during a mix | That mix finishes as it began. The new settings count from the next mix. |
| Want to use **BEAT SYNC** | AutoMix switches it off on both players, and the buttons stay greyed out while AutoMix is on. Afterwards you switch it on again yourself. |
| Load a track on the silent player | That track is mixed in next, and the queue goes on after it. A track that was already there when you switched AutoMix on is replaced by the first unplayed row. |
| Drag a queue row onto PLAYER 1 while only PLAYER 2 plays | The row is loaded without starting and is mixed in next. The queue goes on after it. |
| Double-click a queue row, or press Enter on it | It starts on PLAYER 1 at once, without a mix. The crossfader goes to PLAYER 1 and PLAYER 2 stops. |
| Start the waiting track yourself | Both tracks play and AutoMix waits. When that track has played it is not mixed in again. |
| Change the queue before the mix starts | If another row is now the first unplayed one, that one is loaded instead. The earlier one stays unplayed. |
| Press the next-track button on PLAYER 1 while it plays | The next track starts at once on PLAYER 2, without a mix, and PLAYER 1 stops. With no next track, nothing happens. |
| Press it while only PLAYER 2 plays | The track that waits on PLAYER 1 is passed over: its row is marked played and the next one is loaded. |
| Press it during a mix | Nothing. |
| Press it while no player plays, or both do without a mix | The first unplayed row loads on PLAYER 1, which stays paused or goes on playing, as with Play Queue. |
| Switch AutoMix off before the mix starts | No mix starts. The next track stays loaded and paused. |
| Switch AutoMix off during a mix | That mix is finished, and no other follows. |
| Choose another layout | AutoMix goes off, and PLAYER 2 is paused as usual. |

| Situation | What happens |
| --- | --- |
| The queue has no unplayed row | The track plays to its end and the music stops. The track list does not go on by itself while AutoMix is on. A row you add before the end is still picked up. |
| A row will not load | It is marked played and AutoMix goes on to the next one. |
| Both players play | AutoMix waits until one of them stops. |
| No player plays | AutoMix waits until you press play. |

## In FULL BROWSER

FULL BROWSER draws no deck, so it has no Play Queue or AutoMix chip and
nothing plays from the queue:

- A double-click or Enter on a queue row only shows the note "Choose a layout
  with PLAYER 1 to play from the queue." No row is marked played.
- With Play Queue on, nothing happens at the end of a track.

## Played rows

A row is marked **played**, drawn in grey, when it starts from the queue:
through Play Queue, AutoMix, a double-click, Enter, or a drag onto PLAYER 1.
A track that AutoMix has loaded but not started is not marked yet. A track
loaded from a track list does not mark a queue row.

Played rows stay in the queue. Play Queue and AutoMix skip them, but a
double-click or a drag onto PLAYER 1 plays them again. In the right-click menu, **Mark as
unplayed** takes the mark off the selected rows and **Clear played marks**
takes it off every row.

## Save as playlist

**Save as playlist** asks for a name, prefilled with `Queue`. It creates an
ordinary playlist at the top level of the Playlists tree, last in the list,
holding every row in queue order: played rows and repeats included.

Only tracks in the collection can go into a playlist. A track on a device, or
an Explorer file that is not in the collection, is left out, and the note
after saving says how many were. If no row is in the collection, nothing is
saved. If adding the tracks fails, the new playlist still exists and the
tree shows it as it is. The button is unavailable when the queue is empty or the
library is read-only.

## After a restart

RBXport remembers:

- the queue and the played marks;
- the columns, their order and their widths;
- the Play Queue, AutoMix and Keep this flow going switches;
- whether the Queue panel was open, and its width;
- whether the Queue was in its own window, the place and size of that window,
  and its pin.

If you quit with the Queue window open, it opens again at the next start. The
mix length and the low swap are kept with the other Preferences.
