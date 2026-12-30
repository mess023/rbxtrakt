# AUTOMIX

[Documentation](../README.md) · [User guide](../user/queue.md#automix)

With AUTOMIX on, the next unplayed track of the Queue panel is loaded on the
silent deck and mixed into the last 32 beats of the track that plays that
still have a kick. The new track starts on the frame of a downbeat, both decks
move from the old BPM towards the new one, and the crossfader goes over by
itself. rekordbox's own Automix is a different feature and is not copied here.

| Part | Where |
| --- | --- |
| Planner: where the kick stops, where the mix starts, the tempo curves, what to do next | `src/lib/automix.ts` |
| Controller: loads the queue, reads the waveform, sends and checks the plan | `src/store/useAutomix.ts` |
| Switch, exclusion with PLAY QUEUE, next-track button, layout change | `src/app/App.tsx` |
| Buttons, the disabled BEAT SYNC | `src/views/player/Player.tsx`, `DualDeck.tsx` |
| Crossfader handle that follows the engine | `src/views/player/MixerStrip.tsx` |
| Stored switch (`automix`) | `src/lib/session.ts` |
| Wire types and calls | `src/ipc/types.ts`, `src/ipc/client.ts`; the mock in `src/ipc/backend-mock.ts` |
| Commands `automix_arm`, `automix_cancel`; `AutomixPlanDto`; `TickDto` | `src-tauri/src/commands.rs`, `dto.rs`, `player.rs` |
| Curve, plan check, the mix in the callback | `crates/rbl-deck/src/automix.rs` |
| `Engine::arm_mix`, `Engine::cancel_mix`, the snapshot | `crates/rbl-deck/src/lib.rs` |
| Following a curve in the decode thread | `crates/rbl-deck/src/deck.rs` |

## Interface and engine

The interface decides what is mixed and works out the numbers. The engine
does everything that has to happen at an exact moment.

| Interface | Engine |
| --- | --- |
| Which track comes next, and loading it | |
| Where the mix starts and where the new track is entered | Starts the incoming deck on the output frame where the outgoing one reaches that place |
| The two tempo curves | Plays each deck at the tempo its curve gives |
| How long the fade is | Moves the crossfader |
| | Pauses the outgoing deck at the end of the fade |
| Marks the queue row played once the track sounds | Reports the mix in the deck tick |

A timer in the interface could not do the right-hand column. Deck ticks come
about ten times a second, and a command reaches a deck's decode thread, which
works up to 186 ms ahead of what is heard. A tempo sent to both decks at once
would be heard at a different moment on each, and the beats would drift apart.

## Tempo as a function of track position

A deck in a mix does not get tempo commands over time. It gets a **tempo
curve**: the tempo for each place in its own track. The decode thread reads
the curve at the place it is decoding, so how far it is ahead makes no
difference. Two decks whose curves describe the same BPM at the same beat,
and that start on the same beat, take the same time for every beat. They stay
together by construction and nothing has to correct them against each other.

A curve is a list of points `{ ms, tempo }` in track order:

- Between two points the tempo goes in a straight line.
- Before the first and after the last point that point's tempo holds.
- Two points at one place are a step.

`tempoAt` in `automix.ts` and `TempoCurve::at` in `automix.rs` read a curve
the same way.

## The formula

`n` counts the outgoing track's beats from the start of the mix.

```text
BPM(n) = B0 + (B1 - B0) * n / 64        n = 0..64

outgoing deck, beat n:   tempo = BPM(n) * beat_ms / 60000             n = 0..32
incoming deck, beat k:   tempo = f * BPM(k / f) * beat_ms / 60000     k = 0..64 * f
```

| Symbol | Meaning |
| --- | --- |
| `B0` | The BPM the outgoing deck plays at when the mix starts: its tempo at that place, times the average BPM of the 32 beats in its grid. |
| `B1` | The incoming track's own BPM divided by `f`. It is measured in the grid over the `64 * f` beats of the ramp, not taken from the library. |
| `f` | Beats of the incoming track for each beat of the outgoing one: 1, 2 or 0.5. |
| `beat_ms` | The length of that beat in the deck's own grid. |

An example, 120 BPM into 128 BPM with the outgoing deck at tempo 1:

| `n` | BPM | Outgoing tempo | Incoming tempo |
| ---: | ---: | ---: | ---: |
| 0 | 120 | 1.0000 | 0.9375 |
| 32 | 124 | 1.0333, then paused | 0.96875 |
| 64 | 128 | | 1 |

### Where the kick stops

The 32 beats are the last ones that have a kick. `kickEndMs` finds where the
kick stops in the low end of the outgoing track's detail waveform, 150 columns
a second. `lowsOf` takes that from the three-band detail (`PWV7`), as its low
band, or from the colour detail (`PWV5`) of a track that has no three bands,
as its height times its red:

1. Each beat of the grid gets the loudest column between it and the next
   beat.
2. The track's loud level is the level that 90 % of its beats stay under
   (`LOUD_BEATS`).
3. A beat has a kick when it reaches half of that level (`KICK_SHARE`).
4. A bar has a kick when at least two of its beats do (`KICK_BEATS`). A bar
   that loses a kick to a fill still counts, and one last hit on a bar line
   does not.
5. The kick stops on the bar line that closes the last bar with a kick.

| Outcome | The 32 beats end |
| --- | --- |
| A bar line before the end of the grid | On that bar line. |
| The last bar of the grid has a kick | At the end of the track. |
| No waveform, or it has not been read yet | At the end of the track. |
| No mix on the beat can be made there: the playhead is past its start, or the kick stops within the first 32 beats | At the end of the track, when a mix can be made there. |

The grid is carried on to the end of the track before this (see below), so a
kick that outlasts the grid is found as well. What the track has after the
32 beats is not heard: the outgoing deck is paused at the end of the fade.

### Where the mix starts

`mixStartBeat` takes the latest downbeat (`numbers[i] === 1`) with 32 beats
after it before that end. The beat that closes the 32 may lie up to half a
beat past the end of the track, and it may be the one beat past the end of the
grid. The incoming track is entered at its own first downbeat, so bar lines
fall on bar lines.

A grid can stop before the track does. `toTheEnd` then carries it on to the end
of the track first, with the beat length and the bar count of its last beats, as
`extend_to` in `crates/rbl-analysis/src/tempo.rs` does during analysis. It does
so only when the last 32 beats of the grid lie on a line (see
[Beat lengths](#beat-lengths)). An uneven tail is left alone, and the 32 beats
are then the last ones the grid has.

### Double and half

`f` follows from `tempoFor` in `src/lib/sync.ts`, the choice BEAT SYNC makes,
with the preference `syncDoubleHalf`. When `tempoFor` had to cut the tempo off
at 0.5 or 2, no `f` fits and there is no synced mix.

### Beat lengths

A grid stores whole milliseconds. Read beat by beat, a constant tempo would
become one that shivers. `beatTimes` therefore fits a straight line through
the beats of the window by least squares:

| Every beat within `STRAIGHT_MS` (2.5 ms) of the line | Beat times used | Curve |
| --- | --- | --- |
| Yes | The line: one beat length | One straight ramp |
| No, as in a track played by hand | The grid's own | A step at each beat whose length changes |

Past the end of the incoming track's grid the beats go on at the length of the
last one.

### Joining curves

- The incoming curve ends at a tempo of exactly 1. On an uneven grid that is a
  small step at the last beat.
- The outgoing deck keeps the curve it was on up to the start of the mix, so a
  deck that is still on the ramp of the mix before goes on with it. `B0` is
  read from that curve at the start of the new mix.

## The plan

`automix_arm` takes `{ plan }`, `automix_cancel` takes nothing. Both return
nothing. The `Backend` methods are `automixArm(plan)` and `automixCancel()`.

`AutomixPlan`, with every place in milliseconds of the track it is in:

| Field | Type | Meaning |
| --- | --- | --- |
| `id` | `number` | Chosen by the interface, never 0. A plan sent again gets a new one. |
| `from` | `"a" \| "b"` | The outgoing deck; the other one is the incoming. |
| `fromLoadId`, `toLoadId` | `number` | The loads the plan was made for. A deck that holds another load by then is not mixed. |
| `startMs` | `number \| null` | Where in the outgoing track the incoming one starts. `null`: when the outgoing track has played out. |
| `entryMs` | `number` | Where the incoming track starts. |
| `fadeMs` | `number` | How much of the incoming track the crossfader takes; 0 jumps. |
| `fromCurve` | `TempoPoint[]` | The outgoing deck's curve. Empty leaves its tempo alone. |
| `toCurve` | `TempoPoint[]` | The incoming deck's curve, at least one point. |

| Case | Result of `automix_arm` |
| --- | --- |
| A mix is armed and has not started | The new plan replaces it. |
| A plan that makes no sense: id or load 0, a place that is no time in a track, no `toCurve`, a tempo outside 0.5 to 2, points out of order, more than 4,096 points | Error `malformed`, "The mix could not be planned.", with the reason as detail. |
| Another load on a deck, the incoming deck plays, a mix is running, no audio engine yet | No error, and the plan is not held. The tick says so. |

The interface shows none of these errors. It sends the plan again.

## The tick

`deck:tick` and `deck_state` carry these. They are optional in TypeScript.

| Field | Type | Meaning |
| --- | --- | --- |
| `crossfade` | `number` | Where the crossfader was last put, by hand or by a mix. 0 is deck A, 1 is deck B. |
| `automixId` | `number` | The plan the engine holds, from arming until the fade ends or the mix is let go. 0 for none. |
| `automixRunning` | `boolean` | That mix has started and is still fading. |
| `a.ramping`, `b.ramping` | `boolean` | The deck has a curve of more than one point and its decode thread, up to 186 ms ahead of what is heard, has not passed the last one. True on a paused deck too. |

`crossfade` is not smoothed. `MixerStrip` takes any value it did not send
itself as a move by the engine. The handle and the on-air report, from
which MASTER follows, go along with it. Nothing is sent back, because a position that is
sent ends the fade. After a position of its own the strip ignores other values
until a tick reports that position, for two ticks at most (`STALE_TICKS`):
those can be from before the move.

## The controller

`useAutomix` works by reconciliation. On every tick it compares what there
should be with what the engine says there is, so a load that ends late, a
tempo command that lands after the plan, or a deck moved by hand is put right
on a later tick. No command has to arrive in a certain order.

`chooseAutomix` gives the next step:

| State | Step |
| --- | --- |
| A mix is running, both decks play, or none does | Wait |
| One deck plays, and the other holds a track loaded by hand, or a queue row dropped on it, since AUTOMIX went on | Mix it |
| One deck plays, and the other holds the entry AUTOMIX loaded, still the first unplayed one | Mix it |
| One deck plays, anything else on the other, and the queue has an unplayed entry | Load that entry on the silent deck |
| The same with no unplayed entry | Wait |

What the decks held when AUTOMIX went on, and what a deck has played since,
is "spent": it is never mixed in, and the next entry replaces it. A deck has
played its track when it was the only one playing, when it was mixed in, or when
it played to the end. A waiting track that is started by hand next to the other
one and paused again is still the next one.

The queue's played mark reaches the controller only with the next render. It
keeps the marks it has just made itself (`marked`), so an entry that starts is
never chosen again in the same tick.

From a loaded track to a mix:

1. An entry AUTOMIX loaded is put on its first downbeat with `deck_tempo` 1
   and `deck_seek`. A track loaded by hand stays where it was put until the
   plan is armed.
2. The plan is made on every tick, once both grids are those of the loaded
   tracks. The outgoing track's detail waveform is read once for a load and
   its grid (`lowEnd`, through `loadDetailWaveform`); until it is there the
   plan is the one at the track's end. The plan is sent from `ARM_AHEAD_MS`
   (30 s of the outgoing track) before the start, when two ticks in a row give
   the same plan.
3. The engine holds the plan when `automixId` is its id and `ramping` is not
   false on a deck that got a curve of two points or more. If it does not hold
   it, the plan is sent again after 3 ticks, and the wait doubles with each
   try. Once the engine holds the plan the wait is 3 ticks again.
4. When the mix has started, the controller leaves it alone and marks the
   entry played.
5. If there should be no mix any more, `automix_cancel` takes it back. If it
   had not started, `deck_tempo` 1 then takes the waiting deck off its curve.
   The curve of the outgoing deck is left to the engine, which ends it at the
   start of the mix: a tempo command would stop a ramp of the mix before
   halfway.

An entry that is refused, or whose file the deck cannot open, is marked played
and the next one is loaded.

## The engine

### Arming and starting

`Engine::arm_mix` checks the plan, takes back a mix that has not started, gives
the incoming deck its curve and seeks it to `entryMs`, gives the outgoing deck
its curve, and hands the mix to the audio callback through a queue without a
lock. The callback owns it from there.

For each chunk of output the callback mixes the outgoing deck first. When that
deck reaches `startMs` inside the chunk, the incoming deck starts on that same
output frame. Each block of audio carries its place in the track and the tempo
it was made at, which is how the callback knows the place of each frame.

An armed mix is let go without starting when:

- one of the load ids no longer matches;
- the incoming deck was moved, or plays;
- the outgoing deck jumped past the start instead of playing onto it;
- the incoming deck's audio is not decoded yet when the beat comes;
- a tempo is set on either deck by hand, or `automix_cancel` comes.

`automixId` is then 0, and the interface plans again. When the mix is taken
back from the control side, the outgoing deck's curve is cut at the start of the
mix, so its tempo does not move on towards a track that is not coming.

One atomic word says whether a mix is armed or running. The control side may
take it back and the callback may start it; whichever changes the word first
has it. So a mix that is cancelled at the very moment it starts either runs
whole or not at all.

### While it runs

The crossfader goes in a straight line from where it was at the start to the
incoming deck's end. How far it is follows from the incoming deck's place
between `entryMs` and `entryMs + fadeMs`. It never goes back: after a seek back
or a loop on the incoming deck it waits until the track is that far again. At
the end the outgoing deck is paused.

If the crossfader is not where the callback last put it, somebody moved it.
The mix then ends there, and the outgoing deck is not paused. The same happens
when the incoming deck is paused, or its track ends, before the fade is over.

### Following a curve

The decode thread sets the tempo for each block to the curve's value in the
middle of what the block covers. A step in the curve ends a block early, so no
block spans it. A manual tempo, a load or an unload drops the curve. A seek
does not.

At a tempo of exactly 1 a deck normally plays straight from the file, without
a stretcher. Taking the stretcher out while it holds audio would skip that
audio, or need a seek in the file to read it again. With Master Tempo off the
resampler therefore stays in the path after a return to 1, until the next seek
or load. It settles on whole frames there, so its output is the file. The key
lock also stays after a curve that ends at 1, but a manual tempo of 1 takes it
out, with a seek to the place that was reached.

A stretcher rounds, and over many beats that adds up. While a deck follows a
curve, the stretcher's ratio is held to it with a correction of at most 0.5 %,
so that what is heard stays where the curve says it is.

## Fallbacks

When `syncedMix` finds no mix, `planMix` gives a plan with `startMs: null`,
`fadeMs: 0`, no `fromCurve` and one point of tempo 1 in `toCurve`. The incoming
track starts at its own speed when the outgoing one has played out, at its
first downbeat or at 0 without a grid, and the crossfader jumps.

| No synced mix when | Detail |
| --- | --- |
| A BPM is 0 or a grid is missing | On either track. |
| There is no downbeat with 32 beats after it | In the outgoing track. |
| The playhead is at or past the start | The next track came too late, or somebody seeked. Past the start of the last 32 beats with a kick, the last 32 beats of the track are tried first. |
| The incoming track ends before the fade does | Only checked when its length is known. |
| A tempo in either curve is outside 0.5 to 2 | Or no `f` fits. |

If the next track is ready only after the outgoing one has ended, there is no
deck tick to act on. The controller then asks for `deck_state` every 200 ms,
for at most 75 times (15 s), and starts the track itself: `automix_cancel`,
`deck_tempo` 1, `deck_seek`, `set_crossfade`, `deck_play`.

## When the user steps in

| Action | What the code does |
| --- | --- |
| Crossfader moved during a mix | The engine ends the mix without the pause. Both decks play, so `chooseAutomix` waits. |
| Incoming deck paused during a mix | The engine ends the mix. The outgoing deck plays on, the crossfader stays where it was, and `chooseAutomix` loads the next entry on the paused deck. |
| Incoming deck moved back or looped during a mix | The crossfader waits until the track is that far again, then goes on. |
| Tempo set by hand before the mix | The curve goes and the armed mix is taken back. The next plan starts from the new tempo. |
| Tempo set by hand during a mix | That deck leaves its curve. The fade and the pause go on. |
| BEAT SYNC | Switched off on both decks when AUTOMIX goes on, and disabled (`syncLocked`) while it is on. It does not come back by itself. |
| AUTOMIX switched off | A running mix is finished. An armed one is withdrawn; the loaded track stays on its deck. |
| Queue row dropped on deck 1 while only deck 2 plays | `cueNext`: loaded without starting, and mixed in before the queue goes on. Its row is marked played when it starts. |
| Double-click or Enter on a queue row | `playFromQueue` with `alone`: the row starts on deck 1 at once, the crossfader goes to deck 1 and deck 2 is paused. |
| Waiting track started by hand next to the other one | Both decks play, so `chooseAutomix` waits. The row is marked played when that track is the only one left, or when it has played to its end. |
| Next track on deck 1 while it plays | `skipNext`: the other deck starts at once, as in the late start above, and deck 1 is paused. |
| Next track on deck 1 while only deck 2 plays | The waiting entry is marked played and replaced. |
| Next track during a mix | Nothing. |
| Next track with no deck playing, or with both and no mix | The queue plays on deck 1, as PLAY QUEUE does. |
| A layout with fewer than two decks | AUTOMIX goes off. `hidesSecondDeck` pauses deck 2, and the mixer strip puts the crossfader back in the middle. |

At the end of a track `trackEndedA` does nothing while AUTOMIX is on, so
neither the queue nor the track list continues on deck 1. The stored switch
comes back only with the 2 PLAYER layout and with PLAY QUEUE off
(`sanitiseSession`).

## Tests

All data is synthetic.

| File | Covers |
| --- | --- |
| `src/lib/automix.test.ts` | `tempoAt`; the start of the mix; the low end of both waveforms; where the kick stops, and the mix in the last 32 beats with a kick or, when that cannot be, of the track; the distance between the decks on each of the 32 beats, added up along both curves, for equal, faster, slower, double and half BPM; grids rounded to whole milliseconds; grids that stop before the track does; grids played by hand; a mix that starts on an unfinished ramp; the fallbacks; `chooseAutomix`. |
| `src/store/useAutomix.test.tsx` | The controller against a scripted engine: load, arm once, played marks, a mix in the last 32 beats with a kick, the next mix, sending again with growing waits and the short wait after that, switching off before and during a mix, a track loaded by hand, a queue row dropped on the deck, a waiting track started by hand, a changed queue, entries that will not load, one track after the other in a single tick, the late start, a reset of the audio device, the next-track button. |
| `src/app/App.automix.test.tsx` | The switch in the app: PLAY QUEUE and AUTOMIX exclude each other, BEAT SYNC goes off, a layout change switches it off, the end of a track on deck 1, a queue row dropped or double-clicked while deck 2 plays. |
| `src/views/player/PlayerAutomix.test.tsx` | The buttons, the disabled states, a deck that the engine starts and stops. |
| `src/views/player/MixerStrip.test.tsx` | The handle follows the engine and sends nothing back; a move by hand wins over older ticks, and is not waited for longer than that. |
| `src/store/usePlaybackLoad.test.tsx` | The tempo display when a curve overtakes a request. |
| `src/lib/session.test.ts` | When the stored switch comes back. |
| `src/ipc/mock-automix.test.ts` | The mock's own mix. |
| `crates/rbl-deck/src/automix.rs` (unit) | Whole mixes of click tracks, rendered offline: the distance between the two clicks on each of the 32 beats, under 1 ms with Master Tempo off and under 5 ms with it on; the start on the frame; tempo and crossfader along the way; from deck B to deck A; a mix out of an unfinished ramp; the crossfader or a tempo moved by hand; the incoming deck paused, or moved back; a mix taken back before and after its start; the changes that let a mix go; the plan check; `TempoCurve`. |

The mock differs from the engine in one way: it rejects a plan for another
load, or while a mix runs, where the engine answers without an error.

## Known limits

- **The kick is a level.** A beat has a kick when the low end of the waveform
  is high enough there. A bass note on the beat counts as a kick, and a kick
  that plays on at less than half the track's loud level does not.
- **No waveform, no kick.** A track with neither a three-band nor a colour
  detail waveform is mixed in the last 32 beats of the file, silence and
  fade-out included.
- **As good as the grids.** Both tracks are placed by their beat grids. A grid
  that is off, or whose downbeat is on the wrong beat, is heard in the mix.
- **An uneven grid that stops early.** When the last beats of a grid are not
  evenly spaced it is not carried on. The mix then starts 32 beats before the
  end of the grid, and what the track has after that is not heard.
- **A slow load after the end.** A next track that takes longer than 15 s to be
  ready after the outgoing one has ended is not started.
