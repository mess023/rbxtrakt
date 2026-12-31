# AutoMix

[Documentation](../README.md) · [User guide](../user/queue.md#automix)

With AutoMix on, the next unplayed track of the Queue panel is loaded on the
silent deck and mixed into the last beats of the track that plays that still
have a kick. How many beats is the mix length `L`: 32, 64, 96 or 128, set in
Preferences › AutoMix. The new track starts on the frame of a downbeat, both
decks move from the old BPM towards the new one, and the crossfader goes over
by itself. With the low swap on, the new track comes in with its low band
killed, and some beats into the mix the low band goes over to it.
rekordbox's own Automix is a different feature and is not copied here.

| Part | Where |
| --- | --- |
| Planner: where the kick stops, where the mix starts, the tempo curves, where the low band goes over, what to do next | `src/lib/automix.ts` |
| Controller: loads the queue, reads the waveform, sends and checks the plan | `src/store/useAutomix.ts` |
| Switch, exclusion with Play Queue, next-track button, layout change, the two settings passed to the controller | `src/app/App.tsx` |
| Buttons, the disabled BEAT SYNC | `src/views/player/Player.tsx`, `DualDeck.tsx` |
| Crossfader handle and LOW kill buttons that follow the engine | `src/views/player/MixerStrip.tsx` |
| Stored switch (`automix`) | `src/lib/session.ts` |
| Stored settings (`automix.mixBeats`, `automix.lowSwap`, `automix.lowSwapBeats`), their stops and their sanitising | `src/lib/preferences.ts` |
| Preferences › AutoMix: the pane, its place in the window, the scale under a slider | `src/views/settings/AutomixPane.tsx`, `Preferences.tsx`, `controls.tsx` |
| Wire types and calls | `src/ipc/types.ts`, `src/ipc/client.ts`; the mock in `src/ipc/backend-mock.ts` |
| Commands `automix_arm`, `automix_cancel`; `AutomixPlanDto`; `TickDto`, `DeckTickDto` | `src-tauri/src/commands.rs`, `dto.rs`, `player.rs` |
| Curve, plan check, the mix in the callback, the low swap (`Lows`) | `crates/rbl-deck/src/automix.rs` |
| A kill moved for a mix (`slide_kill`), a strip put in place at once (`settle`) | `crates/rbl-deck/src/mixer.rs` |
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
| Where the low band goes over, when the low swap is on | Kills the incoming deck's low at the start, changes the kills over at that place, and leaves no kill of its own behind when the mix ends |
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

`n` counts the outgoing track's beats from the start of the mix. `L` is the
mix length.

```text
BPM(n) = B0 + (B1 - B0) * n / 2L        n = 0..2L

outgoing deck, beat n:   tempo = BPM(n) * beat_ms / 60000             n = 0..L
incoming deck, beat k:   tempo = f * BPM(k / f) * beat_ms / 60000     k = 0..2L * f
```

| Symbol | Meaning |
| --- | --- |
| `L` | The mix length in beats of the outgoing track: 32, 64, 96 or 128. `planMix` gets it as `mixBeats`. |
| `B0` | The BPM the outgoing deck plays at when the mix starts: its tempo at that place, times the average BPM of the `L` beats in its grid. |
| `B1` | The incoming track's own BPM divided by `f`. It is measured in the grid over the `2L * f` beats of the ramp, not taken from the library. |
| `f` | Beats of the incoming track for each beat of the outgoing one: 1, 2 or 0.5. |
| `beat_ms` | The length of that beat in the deck's own grid. |

The crossfader takes `L` beats and the tempo ramp twice as many:

| `L` | Crossfader, outgoing deck paused after | Tempo ramp |
| ---: | ---: | ---: |
| 32 | 32 beats | 64 beats |
| 64 | 64 beats | 128 beats |
| 96 | 96 beats | 192 beats |
| 128 | 128 beats | 256 beats |

An example for `L` = 32, 120 BPM into 128 BPM with the outgoing deck at
tempo 1:

| `n` | BPM | Outgoing tempo | Incoming tempo |
| ---: | ---: | ---: | ---: |
| 0 | 120 | 1.0000 | 0.9375 |
| 32 | 124 | 1.0333, then paused | 0.96875 |
| 64 | 128 | | 1 |

At another length the same three rows are `n` = 0, `L` and `2L`.

### Where the kick stops

The `L` beats are the last ones that have a kick. `kickEndMs` finds where the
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

| Outcome | The `L` beats end |
| --- | --- |
| A bar line before the end of the grid | On that bar line. |
| The last bar of the grid has a kick | At the end of the track. |
| No waveform, or it has not been read yet | At the end of the track. |
| No mix on the beat can be made there: the playhead is past its start, or the kick stops within the first `L` beats | At the end of the track, when a mix can be made there. |

Where the kick stops does not depend on `L`; whether a mix fits before it
does. A track with 100 beats of kick is mixed where the kick stops at 96
beats, and at the end of the track at 128.

The grid is carried on to the end of the track before this (see below), so a
kick that outlasts the grid is found as well. What the track has after the
`L` beats is not heard: the outgoing deck is paused at the end of the fade.

### Where the mix starts

`mixStartBeat(grid, endMs, mixBeats)` takes the latest downbeat
(`numbers[i] === 1`) with `L` beats after it before that end. The beat that
closes the `L` may lie up to half a beat past the end of the track, and it may
be the one beat past the end of the grid. The incoming track is entered at its
own first downbeat, so bar lines fall on bar lines.

A grid can stop before the track does. `toTheEnd` then carries it on to the end
of the track first, with the beat length and the bar count of its last beats, as
`extend_to` in `crates/rbl-analysis/src/tempo.rs` does during analysis. It does
so only when the last 32 beats of the grid lie on a line (see
[Beat lengths](#beat-lengths)). That window is `TAIL_BEATS` and stays 32 at
every mix length. An uneven tail is left alone, and the `L` beats are then the
last ones the grid has.

### Where the low band goes over

With the low swap on, `planMix` gets the swap point `S` as `lowSwapBeats`: 16,
32, 64 or 96 beats of the outgoing track after the start of the mix. The plan
carries it as `lowSwapMs`, a distance in the incoming track:

```text
lowSwapMs = place of the incoming track's beat S * f after its entry - entryMs
fadeMs    = place of the incoming track's beat L * f after its entry - entryMs
```

Both are read from the same beat times, so on a grid played by hand the swap
is where that beat is, not a share of the fade. Nothing else in the plan
changes with it.

| `lowSwapMs` is `null` when | Detail |
| --- | --- |
| The low swap is off | `lowSwapBeats` is `null`. |
| `S` is not below `L` | The low band goes over inside the fade, or not at all. |
| There is no synced mix | See [Fallbacks](#fallbacks): a jump has no fade to swap in. |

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
| `lowSwapMs` | `number \| null` | How far past `entryMs`, in the incoming track's own time as `fadeMs` is, the low band goes over. `null` leaves the lows alone. |
| `fromCurve` | `TempoPoint[]` | The outgoing deck's curve. Empty leaves its tempo alone. |
| `toCurve` | `TempoPoint[]` | The incoming deck's curve, at least one point. |

`lowSwapMs` is required in TypeScript. On the wire it may be left out:
`AutomixPlanDto` reads a plan without it as one with `null`.

| Case | Result of `automix_arm` |
| --- | --- |
| A mix is armed and has not started | The new plan replaces it. |
| A plan that makes no sense: id or load 0, a place that is no time in a track, no `toCurve`, a tempo outside 0.5 to 2, points out of order, more than 4,096 points | Error `malformed`, "The mix could not be planned.", with the reason as detail. |
| A `lowSwapMs` that is no time in a track, or that is larger than `fadeMs` | The same error. A `lowSwapMs` equal to `fadeMs` is taken. |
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
| `a.lowKill`, `b.lowKill` | `boolean` | The low band of the deck's channel is killed right now, by hand or by a mix. |

`crossfade` is not smoothed. `MixerStrip` takes any value it did not send
itself as a move by the engine. The handle and the on-air report, from
which MASTER follows, go along with it. Nothing is sent back, because a position that is
sent ends the fade. After a position of its own the strip ignores other values
until a tick reports that position, for two ticks at most (`STALE_TICKS`):
those can be from before the move.

The LOW kill button of each channel follows `lowKill` in the same way. A value
the strip did not send itself is a move by the engine: the button is drawn
from it and nothing is sent back. After a kill of its own, and after the flat
channel it starts with, the strip ignores other values until a tick reports
that kill, for two ticks at most. A tick without `lowKill` changes nothing.
The MID and HIGH buttons are not reported and stay the strip's own.

## The controller

`useAutomix` works by reconciliation. On every tick it compares what there
should be with what the engine says there is, so a load that ends late, a
tempo command that lands after the plan, or a deck moved by hand is put right
on a later tick. No command has to arrive in a certain order.

`chooseAutomix` gives the next step:

| State | Step |
| --- | --- |
| A mix is running, both decks play, or none does | Wait |
| One deck plays, and the other holds a track loaded by hand, or a queue row dropped on it, since AutoMix went on | Mix it |
| One deck plays, and the other holds the entry AutoMix loaded, still the first unplayed one | Mix it |
| One deck plays, anything else on the other, and the queue has an unplayed entry | Load that entry on the silent deck |
| The same with no unplayed entry | Wait |

What the decks held when AutoMix went on, and what a deck has played since,
is "spent": it is never mixed in, and the next entry replaces it. A deck has
played its track when it was the only one playing, when it was mixed in, or when
it played to the end. A waiting track that is started by hand next to the other
one and paused again is still the next one.

The queue's played mark reaches the controller only with the next render. It
keeps the marks it has just made itself (`marked`), so an entry that starts is
never chosen again in the same tick.

The two settings reach the controller as plain numbers in `AutomixOptions`.
`App.tsx` reads them from the preferences where it calls `useAutomix`, and the
controller hands them to `planMix` unchanged:

| Option | Value | From |
| --- | --- | --- |
| `mixBeats` | 32, 64, 96 or 128 | `preferences.automix.mixBeats` |
| `lowSwapBeats` | 16, 32, 64 or 96, or `null` | `preferences.automix.lowSwapBeats`, held below the mix length by `lowSwapWithin`, when `preferences.automix.lowSwap` is on; `null` when it is off |

The defaults are a mix of 32 beats, the low swap off and a swap point of 16
beats. `sanitisePreferences` puts the default in place of a stored value that
is not one of the stops, and holds `lowSwapBeats` below `mixBeats`: a swap
point that is not goes to the highest one that is (`lowSwapWithin`). The pane
does the same when the mix length is made shorter, and the swap point does not
go back up with a longer one. The planner and the preferences do not import
from each other.

On macOS a script reads and sets the three as the settings `automix.mixBeats`,
`automix.lowSwap` and `automix.lowSwapBeats` (see
[AppleScript](../user/applescript.md)). `withSetting` in `src/lib/scripting.ts`
refuses a value that `sanitisePreferences` would not keep:

| A script sets | Result |
| --- | --- |
| A mix length or a swap point that is one of the stops | Stored. |
| One that is not a stop, or a swap point that is not below the mix length | Refused, as in "automix.mixBeats cannot be set to 48." |
| A mix length at or below the stored swap point | Stored. Only the mix length is written, so the swap point stays stored as it was. |

In the last case `lowSwapWithin` in `App.tsx` gives the planner the highest
swap point below the mix length, which is also what the pane shows and what
`sanitisePreferences` makes of it whenever the stored preferences are read.

From a loaded track to a mix:

1. An entry AutoMix loaded is put on its first downbeat with `deck_tempo` 1
   and `deck_seek`. A track loaded by hand stays where it was put until the
   plan is armed.
2. The plan is made on every tick, with the two settings as they are then,
   once both grids are those of the loaded tracks. The outgoing track's detail
   waveform is read once for a load and its grid (`lowEnd`, through
   `loadDetailWaveform`); until it is there the plan is the one at the track's
   end. The plan is sent from `ARM_AHEAD_MS` (30 s of the outgoing track)
   before the start, when two ticks in a row give the same plan. A setting
   that changes before the start gives another plan, which is sent under a
   new id.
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

### The low swap

"Low" is the low band of a deck's channel, and the swap uses the kill the LOW
button of the mixer strip uses. A mix swaps the lows when its plan has a
`lowSwapMs` and a `fadeMs` above 0. `Lows` in `automix.rs` holds, for each of
the two channels, the kill as it was before the mix and the kill as the mix
last put it, and whether the lows have gone over.

| Moment | What the engine does | How exact |
| --- | --- | --- |
| The mix is armed | Nothing. No kill is touched before the start. | |
| The incoming deck starts | Remembers the low kill of both channels and kills the incoming channel's low. The incoming strip is put at its gains at once (`settle`) instead of walking to them. | On the frame: the kill is whole on the first frame of the incoming deck that is heard. |
| The incoming deck reaches `entryMs + lowSwapMs` | Switches the incoming channel's low kill off and kills the outgoing channel's low. | At the start of the first chunk of output after that place, so up to one chunk late: 4,096 frames at most (`MIX_FRAMES`). Both strips then walk to the new gain with the time constant of 10 ms every knob has. |
| The mix ends | Settles the kills as in the table below, before the tick says that the mix is over. | At the start of the chunk that ends the mix. |

How the kills are left depends on whether the lows have gone over by then:

| The mix ends | Outgoing channel's low kill | Incoming channel's low kill |
| --- | --- | --- |
| Before the swap | As it was before the mix: the mix has not moved it. | Put back to what it was before the mix. |
| After the swap, the end of the fade included | Put back to what it was before the mix. | Stays off. |

- **Before the swap** the outgoing channel's low kill stays as it was. One that
  was on before the mix stays on.
- **After the swap** the incoming channel's low is on, also when its kill was
  on before the mix, and it stays on. The end of the mix never switches a kill
  on for the incoming channel, so a kill left on that deck before the mix does
  not come back and take the bass from the track that plays on.
- **The swap never goes back.** It follows the same measure as the crossfader:
  how far the incoming deck has come, which only grows. After a seek back or a
  loop on the incoming deck the lows stay swapped.
- **Every end settles the kills that way:** the end of the fade, with the
  outgoing deck paused; a crossfader moved by hand; the incoming deck paused or
  run out; another load on the incoming deck. No channel is left with a low
  kill that the mix put there.
- **A hand wins.** The callback moves a kill only from where it last put it
  (`slide_kill`, a compare and swap). A kill that is somewhere else was moved
  by somebody. From then on the mix leaves that channel's low kill alone: not
  at the swap and not at the end. The other channel and the fade go on. The
  callback looks once a chunk, so a kill moved and moved back within one chunk
  is not seen as a hand.
- **No swap, no kill.** A plan without `lowSwapMs`, a jump, a mix that is let
  go before it starts, a mix whose incoming deck got another load between
  arming and the start, and `automix_cancel` before the start touch no kill.

The snapshot reads `killed(Band::Low)` of both channels (`Snapshot.low_kill`),
which is what the tick's `lowKill` reports.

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
`fadeMs: 0`, `lowSwapMs: null`, no `fromCurve` and one point of tempo 1 in
`toCurve`. The incoming track starts at its own speed when the outgoing one
has played out, at its first downbeat or at 0 without a grid, and the
crossfader jumps. No low kill is touched.

| No synced mix when | Detail |
| --- | --- |
| A BPM is 0 or a grid is missing | On either track. |
| There is no downbeat with `L` beats after it | In the outgoing track. |
| The playhead is at or past the start | The next track came too late, or somebody seeked. Past the start of the last `L` beats with a kick, the last `L` beats of the track are tried first. |
| The incoming track ends before the fade does | Only checked when its length is known. The fade is `L * f` beats of the incoming track. |
| The fade would end between two beats of the incoming track | `L * f` is no whole number: an odd `L` at half the BPM. None of the four lengths in the Preferences is odd. |
| A tempo in either curve is outside 0.5 to 2 | Or no `f` fits. |

Each of these is tested at the length that is set. `planMix` does not try a
shorter mix when the one asked for does not fit.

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
| LOW kill moved by hand during a mix that swaps the lows | The engine leaves that channel's low kill alone from then on, at the swap and at the end. The other channel's kill and the fade go on. See [The low swap](#the-low-swap). |
| Mix length or low swap changed before the mix starts | The next tick's plan is another one. Within 30 s of its start it is armed under a new id and replaces the armed one. Earlier than that the armed one is withdrawn, and the new one is sent when its time comes. A start that now lies behind the playhead gives no synced mix: see [Fallbacks](#fallbacks). |
| Mix length or low swap changed during a mix | Nothing: the running mix keeps the plan it started with. The next mix is planned with the new values. |
| BEAT SYNC | Switched off on both decks when AutoMix goes on, and disabled (`syncLocked`) while it is on. It does not come back by itself. |
| AutoMix switched off | A running mix is finished. An armed one is withdrawn; the loaded track stays on its deck. |
| Queue row dropped on deck 1 while only deck 2 plays | `cueNext`: loaded without starting, and mixed in before the queue goes on. Its row is marked played when it starts. |
| Double-click or Enter on a queue row | `playFromQueue` with `alone`: the row starts on deck 1 at once, the crossfader goes to deck 1 and deck 2 is paused. |
| Waiting track started by hand next to the other one | Both decks play, so `chooseAutomix` waits. The row is marked played when that track is the only one left, or when it has played to its end. |
| Next track on deck 1 while it plays | `skipNext`: the other deck starts at once, as in the late start above, and deck 1 is paused. |
| Next track on deck 1 while only deck 2 plays | The waiting entry is marked played and replaced. |
| Next track during a mix | Nothing. |
| Next track with no deck playing, or with both and no mix | The queue plays on deck 1, as Play Queue does. |
| A layout with fewer than two decks | AutoMix goes off. `hidesSecondDeck` pauses deck 2, and the mixer strip puts the crossfader back in the middle. |

At the end of a track `trackEndedA` does nothing while AutoMix is on, so
neither the queue nor the track list continues on deck 1. The stored switch
comes back only with the 2 PLAYER layout and with Play Queue off
(`sanitiseSession`).

## Tests

All data is synthetic.

| File | Covers |
| --- | --- |
| `src/lib/automix.test.ts` | `tempoAt`; the start of the mix at each length; the low end of both waveforms; where the kick stops, and the mix in the last beats with a kick or, when that cannot be, of the track, at each length; the distance between the decks on each beat of the mix, added up along both curves, for equal, faster, slower, double and half BPM, at each length; a mix of 32 beats without a low swap is the plan it was before the settings existed; where the low band goes over for every pair of length and swap point, at double and half BPM and on a grid played by hand, and when it is `null`; grids rounded to whole milliseconds; grids that stop before the track does; grids played by hand; a mix that starts on an unfinished ramp; the fallbacks, with a track too short or a playhead too far for a longer mix, and a length whose fade would end between two beats of the new track; `chooseAutomix`. |
| `src/store/useAutomix.test.tsx` | The controller against a scripted engine: load, arm once, played marks, a mix in the last 32 beats with a kick, a plan with the length and the low swap of the settings, a new plan when a setting changes before the start and none once the mix runs, the next mix, sending again with growing waits and the short wait after that, switching off before and during a mix, a track loaded by hand, a queue row dropped on the deck, a waiting track started by hand, a changed queue, entries that will not load, one track after the other in a single tick, the late start, a reset of the audio device, the next-track button. |
| `src/app/App.automix.test.tsx` | The switch in the app: Play Queue and AutoMix exclude each other, BEAT SYNC goes off, a layout change switches it off, the end of a track on deck 1, a queue row dropped or double-clicked while deck 2 plays. |
| `src/views/player/PlayerAutomix.test.tsx` | The buttons, the disabled states, a deck that the engine starts and stops. |
| `src/views/player/MixerStrip.test.tsx` | The handle follows the engine and sends nothing back; a move by hand wins over older ticks, and is not waited for longer than that. The same for the LOW button and `lowKill`; the flat channel the strip starts with counts as its own; a tick without `lowKill` changes nothing. |
| `src/lib/preferences.test.ts` | The defaults of the `automix` settings; stored values that are not one of the stops; a stored swap point held below the mix length; the swap points each length offers. |
| `src/views/settings/AutomixPane.test.tsx` | The pane: both scales and the value each slider is on, the hover texts, the mix length in steps of 32 beats, the low swap off and its slider disabled by default, the swap point stopping before the end of the mix and going down with a shorter mix, the pane's place after DJ System, Reset to defaults. |
| `src/store/usePlaybackLoad.test.tsx` | The tempo display when a curve overtakes a request. |
| `src/lib/session.test.ts` | When the stored switch comes back. |
| `src/ipc/mock-automix.test.ts` | The mock's own mix, and its low swap: the kill at the start, the change at the place planned, no kill left at the end; a mix that ends early, by a hand on the crossfader, a pause of the incoming deck or a load on it; a kill that was on the incoming channel before the mix, put back before the swap and left off after it; a mix that ends when the last deck stops and no clock step follows; the incoming track running out before the fade does, and in the step that ends it; a mix from deck B to deck A; a kill moved by hand; no kill touched without a swap, by a plan without `lowSwapMs`, or before the start. |
| `crates/rbl-deck/src/automix.rs` (unit) | Whole mixes of click tracks, rendered offline: the distance between the two clicks on each of the 32 beats, under 1 ms with Master Tempo off and under 5 ms with it on; the start on the frame; tempo and crossfader along the way; from deck B to deck A; a mix out of an unfinished ramp; the crossfader or a tempo moved by hand; the incoming deck paused, or moved back; a mix taken back before and after its start; the changes that let a mix go; the plan check; `TempoCurve`. The low swap, from every combination of kills before the mix: the kill at the start, the change at its place and not before, the outgoing kill back at the end and the incoming low left on; a mix from deck B to deck A with a swap; a swap on the last frame of the fade; two bass tones in place of the clicks, for what is heard before and after the swap; a kill moved by hand; a mix that ends early, before and after the swap, by a hand on the crossfader, a pause of the incoming deck or a load on it; a mix without a swap, and one taken back before its start; a plan whose swap lies outside its fade. |
| `crates/rbl-deck/src/mixer.rs` (unit) | `slide_kill` moves a kill from where it was left and not once somebody else moved it; a kill settled before a deck is heard is whole on its first frame. |
| `crates/rbl-deck/tests/allocations.rs` | A mix with a low swap allocates nothing in the audio callback. |
| `src-tauri/src/player.rs` (unit) | The wire: a plan arrives as it was sent; `lowSwapMs` given, left out and `null`; a swap in a plan without a fade is refused; the tick's `lowKill`, `automixId` and `crossfade`. |

The engine's tests mix over 32 beats only. The engine has no mix length: it
gets `fadeMs`, `lowSwapMs` and the curves, and the lengths are tested in the
planner.

The mock does the mix and the low swap as the engine does, with these
differences:

| Mock | Engine |
| --- | --- |
| Rejects a plan for another load, or while a mix runs | Answers without an error and does not hold the plan |
| Does not check the plan, and takes one while the incoming deck plays | Refuses a plan that makes no sense as `malformed`, and does not hold one while the incoming deck plays |
| Moves on a clock of ten steps a second: the start, the swap and the end fall on the first step at or after their place. The clock stops when no deck plays, and a running mix then ends at once. | Starts on the frame; swaps and ends on a chunk of output |
| Sees a hand in every `set_channel_kill` that differs from what the mix put there, so a kill moved and moved back is the hand's | Looks once a chunk, so that kill is still the mix's |
| Takes the crossfader back with a seek back on the incoming deck | The crossfader never goes back |
| Ends the mix when the outgoing deck gets another load | Fades on, and does not pause that deck at the end |
| Holds the low kill only, for the tick; no audio is made | Every band, in the audio |

## Known limits

- **The kick is a level.** A beat has a kick when the low end of the waveform
  is high enough there. A bass note on the beat counts as a kick, and a kick
  that plays on at less than half the track's loud level does not.
- **No waveform, no kick.** A track with neither a three-band nor a colour
  detail waveform is mixed in the last `L` beats of the file, silence and
  fade-out included.
- **As good as the grids.** Both tracks are placed by their beat grids. A grid
  that is off, or whose downbeat is on the wrong beat, is heard in the mix.
- **An uneven grid that stops early.** When the last beats of a grid are not
  evenly spaced it is not carried on. The mix then starts `L` beats before the
  end of the grid, and what the track has after that is not heard.
- **A slow load after the end.** A next track that takes longer than 15 s to be
  ready after the outgoing one has ended is not started.
- **A longer mix needs more track, and no shorter one is tried.** An outgoing
  track without a downbeat that has `L` beats after it, or an incoming track
  that ends before `L * f` of its beats are over, gets no mix on the beat at
  that length: the outgoing track plays out and the crossfader jumps, also
  where 32 beats would have fitted.
- **A longer mix starts earlier, so the next track is late sooner.** The mix
  starts `L` beats before its end. A next track that is ready only after that
  start is not mixed on the beat, also where the start of a shorter mix was
  still to come.
- **The tempo ramp outlasts the fade.** It takes `2L` beats of the outgoing
  track's count, 256 at the longest. Only the fade is checked against the
  incoming track's length, so a track can end before it is at its own tempo.
  A next mix that starts before the ramp is over starts from the tempo the
  ramp has reached there (see [Joining curves](#joining-curves)).
- **The low swap is on a chunk, not on a frame.** The kill at the start is on
  the incoming deck's first frame. The swap comes up to one chunk of output
  after its beat, and the gains then take some milliseconds to get there.
- **A kill is what the mixer makes of it.** The low swap uses the channel's
  kill, which drives the band to the bottom of the EQ curve that is set, so
  how much low is left depends on that curve.
