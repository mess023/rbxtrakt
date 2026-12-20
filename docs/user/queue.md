# Queue

[Documentation](../README.md)

Line up tracks to play next on PLAYER 1. With **PLAY QUEUE** on, the end of
a track loads and plays the next track from the queue. The queue is RBXport's
own; rekordbox has no such panel.

## Open the panel

Click **Queue** at the top of the icon column on the right of the browser,
above My Tag. The Queue panel takes the place My Tag and Information use:
opening one of the three closes the other two. Closing the panel keeps the
queue.

## Fill and arrange the queue

| To | Do |
| --- | --- |
| Add tracks | Drag them in from a track list. They land before the row under the pointer, or after it on its lower half; dropped below the rows, they go at the end. |
| Reorder | Drag queue rows up or down. A drag on a selected row moves the whole selection. |
| Select | Click a row; Ctrl-click (⌘-click on macOS) adds or removes one; Shift-click selects a range. Up and Down move the selection one row. |
| Remove | Press Delete or Backspace, or choose **Remove from queue** in the right-click menu. Nothing asks for confirmation: the queue is not library data. |
| Play a row now | Double-click it, select it and press Enter, or drag it onto PLAYER 1. |

The same track can be in the queue more than once. Each row shows the title
and artist the track had when it was queued.

The queue holds at most 1,000 tracks. A drag that does not fit adds the first
tracks that do, in list order, and a note says how many were not added.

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

## In FULL BROWSER

FULL BROWSER draws no deck, so it has no PLAY QUEUE chip and nothing plays
from the queue:

- A double-click or Enter on a queue row only shows the note "Choose a layout
  with PLAYER 1 to play from the queue." No row is marked played.
- With PLAY QUEUE on, nothing happens at the end of a track.

## Played rows

A row is marked **played**, drawn in grey, when it starts from the queue:
through PLAY QUEUE, a double-click, Enter, or a drag onto PLAYER 1. A track
loaded from a track list does not mark a queue row.

Played rows stay in the queue. PLAY QUEUE skips them, but a double-click or a
drag onto PLAYER 1 plays them again. In the right-click menu, **Mark as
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

RBXport remembers the queue, the played marks, the PLAY QUEUE switch, and
whether the Queue panel was open.
