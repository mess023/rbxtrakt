# Queue

[Documentation](../README.md)

Line up tracks to play next on PLAYER 1. With **PLAY QUEUE** on, the end of
a track loads and plays the next track from the queue. With **AUTOMIX** on,
the next track is mixed in on the other player instead. The queue is
RBXport's own; rekordbox has no such panel.

## Open the panel

Click **Queue** at the top of the icon column on the right of the browser,
above My Tag. The Queue panel takes the place My Tag and Information use:
opening one of the three closes the other two. Closing the panel keeps the
queue.

Drag the left edge of the panel to make it wider or narrower.

## Fill and arrange the queue

| To | Do |
| --- | --- |
| Add tracks | Right-click a track in a track list and choose **Add To Queue**: every selected track goes at the end, in list order, also while the panel is closed. |
| Add tracks at a place | Drag them in from a track list. They land before the row under the pointer, or after it on its lower half; dropped below the rows, they go at the end. |
| Reorder | Drag queue rows up or down. A drag on a selected row moves the whole selection. |
| Shuffle | Click **Shuffle** at the top of the panel. The rows that have not been played get a random order; played rows stay where they are. Undo does not bring the old order back. |
| Select | Click a row; Ctrl-click (⌘-click on macOS) adds or removes one; Shift-click selects a range. Up and Down move the selection one row. |
| Remove | Press Delete or Backspace, or choose **Remove from queue** in the right-click menu. Nothing asks for confirmation: the queue is not library data. |
| Play a row now | Double-click it, select it and press Enter, or drag it onto PLAYER 1. With AUTOMIX on, see [When you step in](#when-you-step-in). |

The same track can be in the queue more than once. Each row shows the title
and artist the track had when it was queued.

The queue holds at most 1,000 tracks. If not every track fits, only the first
tracks that do are added, in list order, and a note says how many were not.

## PLAY QUEUE

The **PLAY QUEUE** chip sits on PLAYER 1 in the 1 PLAYER, 2 PLAYER and SIMPLE
PLAYER layouts.

| PLAY QUEUE | When the track on PLAYER 1 ends |
| --- | --- |
| On | The first unplayed row, top to bottom, loads on PLAYER 1 and plays. If no unplayed row is left, playback stops. This replaces the usual continuation with the next row of the track list. |
| Off | The usual behavior, as without a queue. |

A row that will not load is marked played too, and PLAY QUEUE moves on to the
next unplayed row. PLAYER 1 shows why the file would not open.

With PLAY QUEUE on, the next-track button on PLAYER 1 also loads the first
unplayed row, and keeps the deck playing or paused as it was. The
previous-track button still moves through the track list.

## AUTOMIX

With **AUTOMIX** on, RBXport mixes the next track into the one that plays. The
new track comes in over the last 32 beats (8 bars) of the old one that still
have a kick, on the beat, while the crossfader and the tempo move over to it.

The **AUTOMIX** chip sits next to PLAY QUEUE. Only one of the two can be on:
switching one on switches the other off.

| Layout | AUTOMIX |
| --- | --- |
| 2 PLAYER | Can be switched on. |
| 1 PLAYER, SIMPLE PLAYER | Greyed out: a mix needs two players. |
| FULL BROWSER | No chip. |

AUTOMIX never starts music by itself. Play a track on one player first.

### What happens

1. One player plays and the other is silent. AUTOMIX loads the first unplayed
   row of the queue on the silent player and leaves it paused on its first
   downbeat, the first beat 1 of its beat grid.
2. The old track reaches the start of its last 32 beats with a kick. The new
   track starts there, and its queue row is marked played.
3. The two tracks play together for 32 beats; see the table below.
4. The old player stops. AUTOMIX loads the next unplayed row on it, and the
   new track goes on to its own BPM.

An example, from a track at 120 BPM into a track at 128 BPM, with the
crossfader at the side of the old track:

| Beat | Old track | New track | Tempo | Crossfader |
| ---: | --- | --- | ---: | --- |
| 0 | Plays | Starts on its first downbeat | 120 BPM | At the old track |
| 16 | Plays | Plays | 122 BPM | In the middle |
| 32 | Stops | Plays | 124 BPM | At the new track |
| 64 | | Plays at its own speed, pitch 0% | 128 BPM | At the new track |

- **The 32 beats are the last ones with a kick.** AUTOMIX finds the last bar
  of the old track that still has a kick, and the 32 beats end on the bar line
  after it. An outro without a kick, a fade-out or silence comes after the mix
  and is not heard. If the kick lasts to the end of the track, the 32 beats
  are the last ones of the track.
- **The 32 beats start on a bar line.** AUTOMIX takes the last beat 1 in the
  old track's beat grid that still has 32 beats after it before the kick
  stops, so the bars of both tracks fall together.
- **A beat grid that stops before the track ends** is carried on to the end at
  the same tempo, so the mix is still in the last 32 beats. If its last beats
  are unevenly spaced, the mix is in the last 32 beats of the grid instead.
- **The tempo starts at what the old track plays at.** If you play it 5%
  faster, the mix starts from there.
- **The crossfader starts from where you left it.** From the middle, it has
  only half the way to go, and the new track is at full volume from its first
  beat.
- **The kick is read from the waveform.** A beat has a kick when the low band
  of the waveform is at least half as high there as in the loud parts of the
  track. A bar has a kick when at least two of its beats do. A bass note on
  the beat counts as a kick too. A track without a waveform is mixed in the
  last 32 beats of the file.
- **Master Tempo stays as you set it on each player.** With it off, the pitch
  moves along with the tempo.
- **A track at double or half the BPM** is mixed at its double or half, so 75
  BPM goes with 150 BPM. The preference **Allow BEAT/BPM SYNC with double/half
  BPM.** in Preferences › Advanced › Others switches this on and off.

### When there is no mix

In these cases the old track plays to its end. Then the crossfader jumps to
the other player and the new track starts there at its own speed, on its
first downbeat, or at its beginning if it has no beat grid.

| Case | Detail |
| --- | --- |
| No beat grid or no BPM | Either track is enough. Analyze your tracks before you use AUTOMIX. |
| Short track | The old track has no bar line with 32 beats after it, or the new track ends before the 32 beats are over. |
| Too late | The old track is already in its last 32 beats when the next track is ready. If only the last 32 beats with a kick have gone by, the mix is in the last 32 beats of the track instead. |
| Tempos too far apart | A player would have to go slower than half speed or faster than double speed. |

### When you step in

What you do by hand goes first.

| You | What AUTOMIX does |
| --- | --- |
| Move the crossfader during a mix | It lets go of the crossfader, and the old player no longer stops after the 32 beats. Both tracks play on; the next track is loaded when one of them stops. |
| Change the tempo of a player during a mix | That player stays at the tempo you set. The crossfader still moves and the old player still stops. |
| Want to use **BEAT SYNC** | AUTOMIX switches it off on both players, and the buttons stay greyed out while AUTOMIX is on. Afterwards you switch it on again yourself. |
| Load a track on the silent player | That track is mixed in next, and the queue goes on after it. A track that was already there when you switched AUTOMIX on is replaced by the first unplayed row. |
| Drag a queue row onto PLAYER 1 while only PLAYER 2 plays | The row is loaded without starting and is mixed in next. The queue goes on after it. |
| Double-click a queue row, or press Enter on it | It starts on PLAYER 1 at once, without a mix. The crossfader goes to PLAYER 1 and PLAYER 2 stops. |
| Start the waiting track yourself | Both tracks play and AUTOMIX waits. When that track has played it is not mixed in again. |
| Change the queue before the mix starts | If another row is now the first unplayed one, that one is loaded instead. The earlier one stays unplayed. |
| Press the next-track button on PLAYER 1 while it plays | The next track starts at once on PLAYER 2, without a mix, and PLAYER 1 stops. With no next track, nothing happens. |
| Press it while only PLAYER 2 plays | The track that waits on PLAYER 1 is passed over: its row is marked played and the next one is loaded. |
| Press it during a mix | Nothing. |
| Press it while no player plays, or both do without a mix | The first unplayed row loads on PLAYER 1, which stays paused or goes on playing, as with PLAY QUEUE. |
| Switch AUTOMIX off before the mix starts | No mix starts. The next track stays loaded and paused. |
| Switch AUTOMIX off during a mix | That mix is finished, and no other follows. |
| Choose another layout | AUTOMIX goes off, and PLAYER 2 is paused as usual. |

| Situation | What happens |
| --- | --- |
| The queue has no unplayed row | The track plays to its end and the music stops. The track list does not go on by itself while AUTOMIX is on. A row you add before the end is still picked up. |
| A row will not load | It is marked played and AUTOMIX goes on to the next one. |
| Both players play | AUTOMIX waits until one of them stops. |
| No player plays | AUTOMIX waits until you press play. |

## In FULL BROWSER

FULL BROWSER draws no deck, so it has no PLAY QUEUE or AUTOMIX chip and
nothing plays from the queue:

- A double-click or Enter on a queue row only shows the note "Choose a layout
  with PLAYER 1 to play from the queue." No row is marked played.
- With PLAY QUEUE on, nothing happens at the end of a track.

## Played rows

A row is marked **played**, drawn in grey, when it starts from the queue:
through PLAY QUEUE, AUTOMIX, a double-click, Enter, or a drag onto PLAYER 1.
A track that AUTOMIX has loaded but not started is not marked yet. A track
loaded from a track list does not mark a queue row.

Played rows stay in the queue. PLAY QUEUE and AUTOMIX skip them, but a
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

RBXport remembers the queue, the played marks, the PLAY QUEUE and AUTOMIX
switches, whether the Queue panel was open, and its width.
