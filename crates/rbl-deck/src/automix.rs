//! A mix from one deck into the other that nobody has to time.
//!
//! Each deck gets its tempo as a function of its own track position
//! ([`TempoCurve`]), so two decks whose curves follow the same BPM, and that
//! start on the same beat, stay on it whatever their buffers hold. What is
//! left is to start the incoming deck on the right frame, to move the
//! crossfader, to swap the lows where the plan asks for it and to stop the
//! outgoing deck, and that is the callback's ([`Automix`]): it is the only
//! place that knows which frame is sounding.
//!
//! The mix crosses over in a queue. One word says whose it is: the control
//! side may take a mix back and the callback may start it, and whichever
//! changes the word first has it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use rtrb::{Consumer, Producer};

use crate::mixer::{Band, Channel, MixerSettings};
use crate::stretch::{MAX_RATIO, MIN_RATIO};
use crate::{Deck, DeckReader};

/// A tempo for every place in a track, in device-rate frames: straight lines
/// between the points, and the first and last value held outside them. Two
/// points on one frame are a step.
#[derive(Debug, Clone, PartialEq)]
pub struct TempoCurve {
    points: Vec<(f64, f32)>,
}

impl TempoCurve {
    /// `None` without points. They are in order: [`AutomixPlan::check`] saw to
    /// that.
    pub fn new(points: Vec<(f64, f32)>) -> Option<Self> {
        (!points.is_empty()).then_some(Self { points })
    }

    /// Whether there is anything to follow, rather than one tempo to go to.
    pub fn moves(&self) -> bool {
        self.points.len() > 1
    }

    pub fn at(&self, frame: f64) -> f32 {
        let after = self.points.partition_point(|&(at, _)| at <= frame);
        let before = after.checked_sub(1).and_then(|last| self.points.get(last));
        match (before, self.points.get(after)) {
            (Some(&(a, from)), Some(&(b, to))) => {
                let (from, to) = (f64::from(from), f64::from(to));
                (from + (to - from) * (frame - a) / (b - a)) as f32
            }
            (Some(&(_, tempo)), None) | (None, Some(&(_, tempo))) => tempo,
            (None, None) => 1.0,
        }
    }

    /// The last point, past which the tempo stays as it is.
    pub fn end(&self) -> f64 {
        self.points.last().map_or(0.0, |&(at, _)| at)
    }

    /// The first step past `frame`.
    pub fn next_step(&self, frame: f64) -> Option<f64> {
        self.points.windows(2).find_map(|pair| match pair {
            &[(a, _), (b, _)] if b <= a && a > frame => Some(a),
            _ => None,
        })
    }

    /// Ends the curve at `frame`, at the tempo it has there.
    pub fn cut(&mut self, frame: f64) {
        let tempo = self.at(frame);
        self.points.retain(|&(at, _)| at < frame);
        self.points.push((frame, tempo));
    }
}

/// A mix as the interface asks for it, in milliseconds of each track.
#[derive(Debug, Clone, PartialEq)]
pub struct AutomixPlan {
    /// Chosen by the caller; 0 is no mix.
    pub id: u64,
    /// The deck that plays. The other one is mixed in.
    pub from: Deck,
    pub from_load: u64,
    pub to_load: u64,
    /// Where in the outgoing track the other one starts; `None` for when it
    /// has played out.
    pub start_ms: Option<f64>,
    /// Where the incoming track starts.
    pub entry_ms: f64,
    /// How much of the incoming track the crossfader takes; 0 is a jump.
    pub fade_ms: f64,
    /// How far into the incoming track, counted from its entry as `fade_ms`
    /// is, the low band goes over to it: its low is killed until there and
    /// the outgoing deck's from there. `None` leaves the lows alone.
    pub low_swap_ms: Option<f64>,
    /// The outgoing deck's tempo curve; empty leaves its tempo alone.
    pub from_curve: Vec<(f64, f32)>,
    /// The incoming deck's tempo curve.
    pub to_curve: Vec<(f64, f32)>,
}

/// A week. No track is longer, and frames counted from it stay exact.
const MAX_MS: f64 = 7.0 * 24.0 * 3_600_000.0;

/// Points a curve may have. A grid that is not even takes two a beat, which
/// is some 1,300 for the longest mix there is: 128 beats at twice the BPM,
/// out of a deck that is still on the curve of the mix before. This is what
/// a decode thread can walk through for every block.
const MAX_POINTS: usize = 4_096;

impl AutomixPlan {
    /// Whether the plan can be played, or what is wrong with it.
    pub fn check(&self) -> std::result::Result<(), &'static str> {
        if self.id == 0 || self.from_load == 0 || self.to_load == 0 {
            return Err("an automix plan needs an id and two loaded tracks");
        }
        // Written so that a NaN fails, as it is in no range.
        let place = |ms: f64| (0.0..=MAX_MS).contains(&ms);
        if !place(self.entry_ms)
            || !place(self.fade_ms)
            || !self.start_ms.is_none_or(place)
            || !self.low_swap_ms.is_none_or(place)
        {
            return Err("an automix place is not a time in a track");
        }
        if self.low_swap_ms.is_some_and(|swap| swap > self.fade_ms) {
            return Err("the lows go over after the end of the fade");
        }
        if self.to_curve.is_empty() {
            return Err("the incoming deck has no tempo curve");
        }
        for curve in [&self.from_curve, &self.to_curve] {
            if curve.len() > MAX_POINTS {
                return Err("a tempo curve has too many points");
            }
            if !curve.iter().all(|(ms, tempo)| {
                (-MAX_MS..=MAX_MS).contains(ms) && (MIN_RATIO..=MAX_RATIO).contains(tempo)
            }) {
                return Err("a tempo curve has a point no deck can play");
            }
            if curve.windows(2).any(|pair| matches!(pair, [(a, _), (b, _)] if b < a)) {
                return Err("a tempo curve goes back in the track");
            }
        }
        Ok(())
    }
}

/// A mix as the callback holds it, in device-rate frames.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Mix {
    pub ticket: u64,
    pub from: Deck,
    pub from_load: u64,
    pub to_load: u64,
    pub start: Option<f64>,
    pub entry: f64,
    pub fade: f64,
    /// How far past `entry` the lows go over; `None` leaves them alone.
    pub low_swap: Option<f64>,
    /// The incoming deck's generation once it was sent to `entry`. Another
    /// one means that it has been moved since.
    pub generation: u32,
}

/// The word both sides share: a ticket, and how far its mix has come. Zero is
/// none, which is also what a mix that never started leaves behind.
const ARMED: u64 = 1;
const RUNNING: u64 = 2;
const DONE: u64 = 3;

fn word(ticket: u64, stage: u64) -> u64 {
    (ticket << 2) | stage
}

/// The control side: hands a mix over, takes it back, and reads how it goes.
pub(crate) struct Control {
    orders: Producer<Mix>,
    held: Arc<AtomicU64>,
    /// One per mix handed over, so that a plan armed twice is two mixes.
    ticket: u64,
    /// The plan of the last ticket.
    id: u64,
    /// The outgoing deck, its load, and where the plan began to change its
    /// tempo: from there its curve is no good without the mix.
    tail: Option<(Deck, u64, f64)>,
}

/// Both ends of the queue. The callback empties it at every buffer, so its
/// length only matters while the device is stopped.
pub(crate) fn queue() -> (Control, Automix) {
    let (producer, consumer) = rtrb::RingBuffer::new(8);
    let held = Arc::new(AtomicU64::new(0));
    let control = Control { orders: producer, held: Arc::clone(&held), ticket: 0, id: 0, tail: None };
    (control, Automix { orders: consumer, held, phase: Phase::Idle })
}

impl Control {
    /// The plan that is held, or 0, and whether its mix is under way.
    pub fn state(&self) -> (u64, bool) {
        let held = self.held.load(Ordering::Acquire);
        if held == word(self.ticket, ARMED) {
            (self.id, false)
        } else if held == word(self.ticket, RUNNING) {
            (self.id, true)
        } else {
            (0, false)
        }
    }

    /// The ticket of the last mix handed over.
    pub fn ticket(&self) -> u64 {
        self.ticket
    }

    pub fn next_ticket(&mut self) -> u64 {
        self.ticket += 1;
        self.ticket
    }

    /// Hands the mix over. False when the callback is not taking any.
    pub fn arm(&mut self, id: u64, mix: Mix, bends: bool) -> bool {
        self.id = id;
        self.tail = mix.start.filter(|_| bends).map(|start| (mix.from, mix.from_load, start));
        // Before the push: the callback believes only the word.
        self.held.store(word(mix.ticket, ARMED), Ordering::Release);
        let sent = self.orders.push(mix).is_ok();
        if !sent {
            self.held.store(0, Ordering::Release);
        }
        sent
    }

    /// Takes back a mix that has not started. False when it has, and then it
    /// runs its course.
    pub fn withdraw(&mut self) -> bool {
        let armed = word(self.ticket, ARMED);
        let _ = self.held.compare_exchange(armed, 0, Ordering::AcqRel, Ordering::Relaxed);
        self.held.load(Ordering::Acquire) == 0
    }

    pub fn take_tail(&mut self) -> Option<(Deck, u64, f64)> {
        self.tail.take()
    }
}

/// One channel's low kill in a mix that swaps the lows.
#[derive(Debug, Clone, Copy)]
struct Low {
    deck: Deck,
    /// As it was before the mix. The outgoing one goes back to it, and the
    /// incoming one does as long as the lows have not gone over.
    before: bool,
    /// As the mix last put it. `None` once somebody else has moved it: from
    /// then on it is theirs.
    last: Option<bool>,
}

impl Low {
    fn of(strip: &MixerSettings, deck: Deck) -> Self {
        let before = strip.channels.get(deck.index()).is_some_and(|channel| channel.killed(Band::Low));
        Self { deck, before, last: Some(before) }
    }

    /// Puts the kill at `kill`, and lets go of it when somebody else has
    /// moved it since the mix did.
    fn put(&mut self, strip: &MixerSettings, kill: bool) {
        let (Some(last), Some(channel)) = (self.last, strip.channels.get(self.deck.index())) else { return };
        self.last = channel.slide_kill(Band::Low, last, kill).then_some(kill);
    }
}

/// The low kills of the outgoing channel and of the incoming one.
#[derive(Debug, Clone, Copy)]
struct Lows {
    from: Low,
    to: Low,
    /// Whether the lows have gone over. From then on the incoming one stays
    /// on, whatever it was before the mix.
    swapped: bool,
}

impl Lows {
    /// Remembers both as they are, and kills the incoming one.
    fn start(strip: &MixerSettings, from: Deck) -> Self {
        let mut lows = Self { from: Low::of(strip, from), to: Low::of(strip, from.other()), swapped: false };
        lows.run(strip, false);
        lows
    }

    /// While the mix runs: the incoming low is killed until the lows have
    /// gone over, and the outgoing one from then on. Asked for at every
    /// chunk, which is how a kill that somebody else moved is seen.
    fn run(&mut self, strip: &MixerSettings, swapped: bool) {
        self.swapped = swapped;
        let (from, to) = if swapped { (true, false) } else { (self.from.before, true) };
        self.from.put(strip, from);
        self.to.put(strip, to);
    }

    /// When the mix ends: the outgoing one as it was before it, and the
    /// incoming one as well when the lows have not gone over. Once they have
    /// it is left on: the end of a mix never kills the low of the track that
    /// plays on, not even one that was killed before the mix.
    fn back(mut self, strip: &MixerSettings) {
        let (from, to) = (self.from.before, self.to.before);
        self.from.put(strip, from);
        if !self.swapped {
            self.to.put(strip, to);
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Phase {
    Idle,
    Armed(Mix),
    /// The crossfader's place at the start, where it was last put, and how
    /// much of the fade was done by then, 0 to 1. And the low kills, in a mix
    /// that swaps the lows.
    Running { mix: Mix, start: f32, last: f32, done: f64, lows: Option<Lows> },
}

/// How far past the start the outgoing deck may be when it is first heard
/// there, in frames. Playing onto it leaves less than one frame's worth of
/// tempo; anything more is a seek past it.
const LATE: f64 = 4.0;

/// The callback's side. Realtime: atomics and arithmetic, nothing else.
pub(crate) struct Automix {
    orders: Consumer<Mix>,
    held: Arc<AtomicU64>,
    phase: Phase,
}

/// The outgoing deck's reader and the incoming one's.
fn pair(readers: &mut [DeckReader], from: Deck) -> Option<(&mut DeckReader, &mut DeckReader)> {
    let [a, b] = readers else { return None };
    Some(if from == Deck::A { (a, b) } else { (b, a) })
}

impl Automix {
    /// Before the decks are mixed into a chunk: takes a new mix, lets go of
    /// one that no longer stands, moves the crossfader of one that runs.
    pub fn begin(&mut self, readers: &mut [DeckReader], strip: &MixerSettings) {
        // None is sent while one runs, so the newest is the one that counts.
        while let Ok(mix) = self.orders.pop() {
            self.phase = Phase::Armed(mix);
        }
        for reader in readers.iter_mut() {
            reader.watch = None;
        }
        match self.phase {
            Phase::Idle => {}
            Phase::Running { .. } => self.fade(readers, strip),
            Phase::Armed(mix) => {
                let Some((from, to)) = pair(readers, mix.from) else { return };
                let stands = self.held.load(Ordering::Acquire) == word(mix.ticket, ARMED)
                    && from.clock.load_id() == mix.from_load
                    && to.clock.load_id() == mix.to_load
                    && to.clock.generation() == mix.generation
                    && !to.clock.sounding();
                if stands {
                    from.watch = mix.start;
                    // Makes room for the audio at the entry well before it is
                    // wanted: only the callback can drop what is in the ring.
                    to.ready();
                } else {
                    self.let_go(&mix, to);
                }
            }
        }
    }

    /// The order the decks are mixed in: the outgoing one first while a mix
    /// waits for it, so that the incoming one can start in the same chunk.
    pub fn order(&self) -> [usize; 2] {
        match self.phase {
            Phase::Armed(Mix { from: Deck::B, .. }) => [1, 0],
            _ => [0, 1],
        }
    }

    /// After deck `mixed` went into the chunk: starts the incoming deck on
    /// the frame where the outgoing one reached the start, or ran out. In a
    /// mix that swaps the lows, the incoming one is killed here.
    pub fn after(
        &mut self,
        mixed: usize,
        readers: &mut [DeckReader],
        channels: &mut [Channel],
        strip: &MixerSettings,
    ) {
        let Phase::Armed(mix) = self.phase else { return };
        if mixed != mix.from.index() {
            return;
        }
        let Some((from, to)) = pair(readers, mix.from) else { return };
        let frame = match from.crossed {
            Some((_, past)) if past > LATE => return self.let_go(&mix, to),
            Some((frame, _)) => frame,
            None if from.clock.played_out() => from.rendered,
            None => return,
        };
        if !to.ready() {
            // The other track is not decoded yet. A beat that is gone does
            // not come back; after the end of a track it can only be late.
            if from.crossed.is_some() {
                self.let_go(&mix, to);
            }
            return;
        }
        let (armed, running) = (word(mix.ticket, ARMED), word(mix.ticket, RUNNING));
        if self.held.compare_exchange(armed, running, Ordering::AcqRel, Ordering::Relaxed).is_err() {
            return self.let_go(&mix, to);
        }
        to.clock.set_start_in(frame as u64);
        to.clock.set_playing(true);
        // A load since `begin` has stopped the deck already, and what it loads
        // must not start by itself. `fade` then ends the mix.
        if to.clock.load_id() != mix.to_load {
            to.clock.set_playing(false);
        }
        // After `set_playing`: the decode thread must not see neither.
        to.clock.disarm(mix.ticket);
        let at = strip.crossfade();
        // A jump has no time in which to swap anything, and a deck that was
        // loaded again since `begin` is not this mix's to kill.
        let lows = (mix.low_swap.is_some() && mix.fade > 0.0 && to.clock.load_id() == mix.to_load)
            .then(|| Lows::start(strip, mix.from));
        if lows.is_some() {
            // The incoming deck goes into this chunk next, and its strip
            // would walk to the kill under the first of its sound. It is
            // silent until then, so the kill is put there at once.
            let entering = mix.from.other().index();
            if let (Some(channel), Some(settings)) = (channels.get_mut(entering), strip.channels.get(entering)) {
                channel.settle(settings, strip.curve());
            }
        }
        self.phase = Phase::Running { mix, start: at, last: at, done: 0.0, lows };
        if mix.fade <= 0.0 {
            self.fade(readers, strip);
        }
    }

    /// Puts the crossfader where the incoming track is in its fade, and ends
    /// the mix there. Somebody else moving it ends the mix as well, and so
    /// does pausing the incoming deck; the outgoing deck is then left playing.
    ///
    /// The crossfader never goes back: after a seek back or a loop on the
    /// incoming deck it waits until the track is that far again. The lows go
    /// over by the same place. However the mix ends, the outgoing one is put
    /// back as it was before it, and so is the incoming one unless the lows
    /// have gone over: from there it stays on.
    fn fade(&mut self, readers: &mut [DeckReader], strip: &MixerSettings) {
        let Phase::Running { mix, start, last, done, mut lows } = self.phase else { return };
        let Some((from, to)) = pair(readers, mix.from) else { return };
        if to.clock.load_id() == mix.to_load {
            let place = if mix.fade > 0.0 {
                ((to.clock.position() as f64 - mix.entry) / mix.fade).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let done = place.max(done);
            // Also when it ran out before the fade did; at the end of the
            // fade it makes no difference any more.
            let stopped = done < 1.0 && !to.clock.playing();
            let end = if mix.from == Deck::A { 1.0 } else { 0.0 };
            let at = if done < 1.0 { start + (end - start) * done as f32 } else { end };
            if !stopped && strip.slide_crossfade(last, at) {
                // In the chunk that ends the fade as well: a plan may have
                // the lows go over on its last frame, and a fade that was
                // played out has always swapped them.
                if let (Some(lows), Some(swap)) = (lows.as_mut(), mix.low_swap) {
                    lows.run(strip, done * mix.fade >= swap);
                }
                if done < 1.0 {
                    self.phase = Phase::Running { mix, start, last: at, done, lows };
                    return;
                }
                if from.clock.load_id() == mix.from_load {
                    from.clock.set_start_in(0);
                    from.clock.set_playing(false);
                }
            }
        }
        // Before the word says that the mix is over.
        if let Some(lows) = lows {
            lows.back(strip);
        }
        self.held.store(word(mix.ticket, DONE), Ordering::Release);
        self.phase = Phase::Idle;
    }

    /// Forgets a mix that never started.
    fn let_go(&mut self, mix: &Mix, to: &DeckReader) {
        let armed = word(mix.ticket, ARMED);
        let _ = self.held.compare_exchange(armed, 0, Ordering::AcqRel, Ordering::Relaxed);
        to.clock.disarm(mix.ticket);
        self.phase = Phase::Idle;
    }
}

/// Whole mixes, rendered offline: click tracks written here, a sink pulled by
/// hand, and both decode threads kept in step with it, so that what comes out
/// does not depend on how busy the machine is.
///
/// The deck that plays clicks on the left and the one mixed in on the right,
/// so the distance between the two can be measured in the output itself.
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a fixture that fails is a test that fails")]
#[allow(clippy::float_cmp, reason = "a tempo of 1.0 and a fader at its end are exact, and that is the assertion")]
mod tests {
    use super::*;

    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Duration;

    use crate::deck::Command;
    use crate::{DeckSnapshot, Engine, EventSink, NullSink, Sink, Snapshot};

    const RATE: u32 = 44_100;
    /// The beats of the outgoing track both decks sound for, and the beats the
    /// tempo takes.
    const MIX: f64 = 32.0;
    const RAMP: f64 = 64.0;
    /// A pulse is this far into its beat, clear of the fade a deck starts with.
    const OFF_BEAT: f64 = 0.125;

    /// A click track: its tempo, and the frame of its first beat.
    #[derive(Clone, Copy)]
    struct Track {
        bpm: f64,
        first: f64,
    }

    impl Track {
        fn beat(self, n: f64) -> f64 {
            self.first + n * 60.0 * f64::from(RATE) / self.bpm
        }

        fn beat_ms(self, n: f64) -> f64 {
            self.beat(n) * 1000.0 / f64::from(RATE)
        }

        /// Writes the track with a click every `every` beats, on one side:
        /// 8 ms of a 1 kHz tone under a Hann window, the same on both sides of
        /// its middle, so the middle of its energy is where it is.
        fn write(self, path: &std::path::Path, beats: u32, every: f64, right: bool) {
            const HALF: f64 = 176.0;
            let total = self.beat(f64::from(beats)) as usize;
            let mut samples = vec![0_i16; total * 2];
            for click in 0_u32.. {
                let middle = self.beat((f64::from(click) + OFF_BEAT) * every);
                if middle + HALF >= total as f64 {
                    break;
                }
                let (from, to) = ((middle - HALF).ceil() as usize, (middle + HALF) as usize);
                for frame in from..to {
                    let at = frame as f64 - middle;
                    let window = 0.5 + 0.5 * (std::f64::consts::PI * at / HALF).cos();
                    let tone = (std::f64::consts::TAU * 1_000.0 * at / f64::from(RATE)).cos();
                    samples[frame * 2 + usize::from(right)] = (window * tone * 16_000.0) as i16;
                }
            }
            save(path, &samples);
        }

        /// Writes the track as one tone of 60 Hz on one side instead of
        /// clicks, rising from nothing on its first beat: what a low kill
        /// takes away, which a click is not.
        fn write_bass(self, path: &std::path::Path, beats: u32, right: bool) {
            let total = self.beat(f64::from(beats)) as usize;
            let mut samples = vec![0_i16; total * 2];
            for (frame, sides) in samples.chunks_exact_mut(2).enumerate() {
                let at = frame as f64 - self.first;
                let tone = (std::f64::consts::TAU * 60.0 * at / f64::from(RATE)).sin();
                sides[usize::from(right)] = (tone * 16_000.0) as i16;
            }
            save(path, &samples);
        }
    }

    /// A WAV of 16 bits and two sides at `RATE`.
    fn save(path: &std::path::Path, samples: &[i16]) {
        let data = u32::try_from(samples.len() * 2).unwrap();
        let mut out = Vec::with_capacity(44 + samples.len() * 2);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16_u32.to_le_bytes());
        out.extend_from_slice(&1_u16.to_le_bytes());
        out.extend_from_slice(&2_u16.to_le_bytes());
        out.extend_from_slice(&RATE.to_le_bytes());
        out.extend_from_slice(&(RATE * 4).to_le_bytes());
        out.extend_from_slice(&4_u16.to_le_bytes());
        out.extend_from_slice(&16_u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data.to_le_bytes());
        for sample in samples {
            out.extend_from_slice(&sample.to_le_bytes());
        }
        std::fs::write(path, out).unwrap();
    }

    /// `bpm` as a mix has it after `n` of its beats, on the way to `target`.
    fn bpm_at(bpm: f64, target: f64, n: f64) -> f64 {
        bpm + (target - bpm) * n / RAMP
    }

    /// The tempo that has `track` at the BPM of the mix, from its beat `first`
    /// on and for `beats` beats of the mix, `per` of the track's to each.
    fn curve(track: Track, first: f64, per: f64, (bpm, target): (f64, f64), beats: f64) -> Vec<(f64, f32)> {
        [0.0, beats]
            .into_iter()
            .map(|n| (track.beat_ms(first + n * per), (bpm_at(bpm, target, n) * per / track.bpm) as f32))
            .collect()
    }

    /// The mix out of deck A's `out`, `at` beats into it, at `bpm` by then,
    /// into deck B's `into` at its first beat.
    fn plan(out: Track, at: f64, bpm: f64, into: Track, per: f64) -> AutomixPlan {
        let way = (bpm, into.bpm / per);
        AutomixPlan {
            id: 7,
            from: Deck::A,
            from_load: 1,
            to_load: 2,
            start_ms: Some(out.beat_ms(at)),
            entry_ms: into.beat_ms(0.0),
            fade_ms: into.beat_ms(MIX * per) - into.beat_ms(0.0),
            low_swap_ms: None,
            from_curve: curve(out, at, 1.0, way, MIX),
            to_curve: curve(into, 0.0, per, way, RAMP),
        }
    }

    struct Rig {
        engine: Engine,
        sink: Arc<NullSink>,
        dir: tempfile::TempDir,
        /// The output so far, left and right.
        heard: [Vec<f32>; 2],
    }

    impl Rig {
        fn new(master_tempo: bool) -> Self {
            let (tx, rx) = mpsc::channel();
            let events: EventSink = Arc::new(|_: crate::DeckEvent| {});
            let engine = Engine::with_sink(
                move |render| {
                    let sink = Arc::new(NullSink::new(RATE, render));
                    tx.send(Arc::clone(&sink)).unwrap();
                    Ok(sink as Arc<dyn Sink>)
                },
                &events,
            )
            .unwrap();
            for deck in Deck::ALL {
                engine.set_master_tempo(deck, master_tempo);
            }
            let dir = tempfile::tempdir().unwrap();
            Self { engine, sink: rx.recv().unwrap(), dir, heard: [Vec::new(), Vec::new()] }
        }

        /// The usual start of a test: `out` plays on A and `into` waits on B.
        fn mixing(master_tempo: bool, out: Track, into: Track, per: f64) -> Self {
            let mut rig = Self::new(master_tempo);
            rig.load(Deck::A, 1, out, 44, 1.0);
            rig.load(Deck::B, 2, into, (80.0 * per) as u32, per);
            rig.engine.play(Deck::A);
            rig.pull();
            rig
        }

        fn load(&self, deck: Deck, load: u64, track: Track, beats: u32, every: f64) {
            let path: PathBuf = self.dir.path().join(format!("{load}.wav"));
            track.write(&path, beats, every, deck == Deck::B);
            self.engine.load_as(deck, &path, load);
            self.sync();
            assert_eq!(self.engine.deck(deck).unwrap().clock().load_id(), load, "the fixture did not load");
        }

        /// Until both threads have done what they were told and filled their
        /// rings: see `Command::Sync`.
        fn sync(&self) {
            for deck in &self.engine.decks {
                let (tx, rx) = mpsc::channel();
                deck.send(Command::Sync(tx.clone()));
                deck.send(Command::Sync(tx));
                for _ in 0..2 {
                    rx.recv_timeout(Duration::from_secs(20)).expect("a decode thread does not answer");
                }
            }
        }

        /// One callback, and the decks after it.
        fn pull(&mut self) -> Snapshot {
            self.sync();
            for frame in self.sink.pull(512).chunks_exact(2) {
                self.heard[0].push(frame[0]);
                self.heard[1].push(frame[1]);
            }
            self.engine.snapshot()
        }

        fn until(&mut self, what: &str, done: impl Fn(&Snapshot) -> bool) -> Snapshot {
            for _ in 0..8_000 {
                let now = self.pull();
                if done(&now) {
                    return now;
                }
            }
            panic!("never came to it: {what}");
        }

        /// Plays the mix that is armed until its fade is over.
        fn through(&mut self) -> Snapshot {
            self.until("the mix starts", |now| now.automix_running);
            self.until("the mix ends", |now| now.automix_id == 0)
        }
    }

    /// Where the clicks are in one channel: the middle of each one's energy,
    /// in frames.
    fn clicks(channel: &[f32]) -> Vec<f64> {
        let mut found = Vec::new();
        let mut at = 0;
        while at < channel.len() {
            if channel[at].abs() < 0.002 {
                at += 1;
                continue;
            }
            // The key lock smears a click over some tens of milliseconds, so
            // the first sound of it says little about where it is.
            let near = &channel[at..(at + 4_000).min(channel.len())];
            let peak = at + near.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
            let (mut energy, mut moment) = (0.0, 0.0);
            for (frame, sample) in channel.iter().enumerate().take(peak + 800).skip(peak.saturating_sub(800)) {
                let power = f64::from(*sample).powi(2);
                energy += power;
                moment += power * frame as f64;
            }
            found.push(moment / energy);
            at = peak + 4_000;
        }
        found
    }

    /// How far the incoming click is behind the outgoing one, on each of the
    /// 32 beats, in ms. `lead` is the outgoing clicks before the start.
    fn distances(out: &[f32], into: &[f32], lead: usize) -> Vec<f64> {
        let (out, into) = (clicks(out), clicks(into));
        (0..MIX as usize).map(|n| (into[n] - out[lead + n]) * 1000.0 / f64::from(RATE)).collect()
    }

    fn worst(distances: &[f64]) -> f64 {
        distances.iter().fold(0.0, |worst, distance| distance.abs().max(worst))
    }

    /// The BPM of the outgoing and the incoming track, and how many of the
    /// incoming one's beats go to one of the outgoing one's.
    const PAIRS: [(f64, f64, f64); 5] =
        [(128.0, 128.0, 1.0), (126.0, 133.0, 1.0), (140.0, 126.0, 1.0), (87.0, 172.0, 2.0), (174.0, 88.0, 0.5)];

    fn whole_mix(master_tempo: bool, (from, to, per): (f64, f64, f64)) -> Vec<f64> {
        let out = Track { bpm: from, first: 13_000.0 };
        let into = Track { bpm: to, first: 31_000.0 };
        let mut rig = Rig::mixing(master_tempo, out, into, per);
        rig.engine.arm_mix(&plan(out, 4.0, from, into, per)).unwrap();
        rig.through();
        distances(&rig.heard[0], &rig.heard[1], 4)
    }

    #[test]
    fn two_click_tracks_stay_within_a_millisecond_through_a_whole_mix() {
        for pair in PAIRS {
            let distances = whole_mix(false, pair);
            assert!(worst(&distances) < 1.0, "{pair:?} came apart: {distances:?}");
        }
    }

    /// Rubber Band places a click to within a fraction of a millisecond of its
    /// own, on top of what the decks are apart, so the bound is wider here.
    #[cfg(feature = "rubberband")]
    #[test]
    fn two_click_tracks_stay_together_with_the_pitch_held() {
        for pair in [(126.0, 133.0, 1.0), (140.0, 126.0, 1.0), (87.0, 172.0, 2.0)] {
            let distances = whole_mix(true, pair);
            assert!(worst(&distances) < 5.0, "{pair:?} came apart: {distances:?}");
        }
    }

    /// Tracks of one tempo with their beats on whole frames, neither of them
    /// stretched: what is measured is the start alone, and a start that is one
    /// frame out is one frame here.
    #[test]
    fn the_incoming_deck_starts_on_the_frame() {
        let out = Track { bpm: 120.0, first: 13_001.0 };
        let into = Track { bpm: 120.0, first: 20_000.0 };
        let mut rig = Rig::mixing(false, out, into, 1.0);
        rig.engine.arm_mix(&plan(out, 4.0, 120.0, into, 1.0)).unwrap();
        rig.through();
        let frames = worst(&distances(&rig.heard[0], &rig.heard[1], 4)) * f64::from(RATE) / 1000.0;
        // The gain falls and rises under the clicks, which moves the middle of
        // their energy by a third of a frame; a start one frame out adds one.
        assert!(frames < 0.75, "the decks are {frames} frames apart");
    }

    #[test]
    fn a_mix_moves_the_tempo_and_the_crossfader_and_stops_the_outgoing_deck() {
        let out = Track { bpm: 126.0, first: 13_000.0 };
        let into = Track { bpm: 133.0, first: 31_000.0 };
        let mut rig = Rig::mixing(false, out, into, 1.0);
        rig.engine.mixer().set_crossfade(0.25);
        rig.engine.arm_mix(&plan(out, 4.0, 126.0, into, 1.0)).unwrap();

        // Armed: held, not running, and nothing has moved.
        let armed = rig.pull();
        assert_eq!((armed.automix_id, armed.automix_running, armed.crossfade), (7, false, 0.25));
        assert!(armed.a.ramping && armed.b.ramping && armed.a.playing && !armed.b.playing);
        assert_eq!(armed.b.position_frames, 31_000, "the incoming deck waits at its entry");

        // Started, on the chunk that has the start in it.
        let started = rig.until("the mix starts", |now| now.automix_running);
        assert!(started.a.playing && started.b.playing);
        let since = |now: DeckSnapshot, place: f64| now.position_frames as f64 - place;
        assert!((0.0..=512.0).contains(&since(started.a, out.beat(4.0))), "{started:?}");
        assert!((0.0..=512.0).contains(&since(started.b, into.beat(0.0))), "{started:?}");
        assert_eq!(started.crossfade, 0.25, "the crossfader starts from where it is");

        // Halfway in, halfway across.
        let middle = into.beat(MIX / 2.0) as u64;
        let half = rig.until("the middle", |now| now.b.position_frames >= middle);
        assert!((half.crossfade - 0.625).abs() < 0.002, "halfway the crossfader was at {}", half.crossfade);
        assert_eq!((half.automix_id, half.automix_running), (7, true));

        // Over at the 32nd beat: all the way across, the outgoing deck stopped
        // there, both of them halfway between the two tempos.
        let over = rig.until("the mix ends", |now| now.automix_id == 0);
        assert_eq!((over.crossfade, over.automix_running), (1.0, false));
        assert!(!over.a.playing && !over.a.played_out && over.b.playing);
        assert!(since(over.b, into.beat(MIX)).abs() < 1_024.0, "{over:?}");
        assert!(since(over.a, out.beat(4.0 + MIX)).abs() < 1_024.0, "{over:?}");
        assert!((over.a.tempo - 129.5 / 126.0).abs() < 1e-3, "the outgoing deck ended at {}", over.a.tempo);
        // The decode thread is a ring ahead, a third of a beat of the ramp.
        assert!((over.b.tempo - 129.5 / 133.0).abs() < 1e-3, "the incoming deck was at {}", over.b.tempo);
        assert!(over.b.ramping);

        // And at the 64th at its own speed, to the last bit.
        let home = into.beat(RAMP) as u64;
        let done = rig.until("the ramp ends", |now| now.b.position_frames >= home);
        assert_eq!((done.b.tempo, done.b.ramping), (1.0, false));
    }

    #[test]
    fn a_mix_goes_from_deck_b_to_deck_a_as_well() {
        let out = Track { bpm: 126.0, first: 13_000.0 };
        let into = Track { bpm: 133.0, first: 31_000.0 };
        let mut rig = Rig::new(false);
        rig.load(Deck::B, 1, out, 44, 1.0);
        rig.load(Deck::A, 2, into, 80, 1.0);
        rig.engine.play(Deck::B);
        rig.pull();
        rig.engine.arm_mix(&AutomixPlan { from: Deck::B, ..plan(out, 4.0, 126.0, into, 1.0) }).unwrap();
        let over = rig.through();
        assert_eq!(over.crossfade, 0.0);
        assert!(over.a.playing && !over.b.playing);
        let distances = distances(&rig.heard[1], &rig.heard[0], 4);
        assert!(worst(&distances) < 1.0, "the decks came apart: {distances:?}");
    }

    /// The deck that plays is still on its way from the last mix when it is
    /// mixed out itself: its new curve is the old one with the next behind it.
    #[test]
    fn a_mix_out_of_a_deck_that_is_still_on_its_ramp_stays_together() {
        let first = Track { bpm: 126.0, first: 13_000.0 };
        let second = Track { bpm: 133.0, first: 31_000.0 };
        let third = Track { bpm: 128.0, first: 9_000.0 };
        let mut rig = Rig::mixing(false, first, second, 1.0);
        let before = plan(first, 4.0, 126.0, second, 1.0);
        rig.engine.arm_mix(&before).unwrap();
        rig.through();

        rig.load(Deck::A, 3, third, 80, 1.0);
        rig.engine.mixer().set_crossfade(0.5);
        let silence = rig.heard[0].len();
        // 40 beats in, of the 64 that the first ramp takes.
        let bpm = bpm_at(126.0, 133.0, 40.0);
        let mut next = plan(second, 40.0, bpm, third, 1.0);
        let start = next.start_ms.unwrap();
        let mut bent: Vec<_> = before.to_curve.iter().copied().filter(|&(ms, _)| ms < start).collect();
        bent.append(&mut next.from_curve);
        rig.engine
            .arm_mix(&AutomixPlan { id: 8, from: Deck::B, from_load: 2, to_load: 3, from_curve: bent, ..next })
            .unwrap();
        let over = rig.through();
        assert!(over.a.playing && !over.b.playing);
        assert_eq!(over.crossfade, 0.0);
        let distances = distances(&rig.heard[1], &rig.heard[0][silence..], 40)
            .iter()
            .map(|ms| ms + silence as f64 * 1000.0 / f64::from(RATE))
            .collect::<Vec<_>>();
        assert!(worst(&distances) < 1.0, "the decks came apart: {distances:?}");
    }

    /// Two tracks and a plan for them, for the tests about what happens to a
    /// mix rather than about how it sounds.
    fn armed() -> (Rig, AutomixPlan, u64) {
        armed_with(None)
    }

    /// The same, with the lows going over after that share of the fade.
    fn armed_with(swap: Option<f64>) -> (Rig, AutomixPlan, u64) {
        let out = Track { bpm: 126.0, first: 13_000.0 };
        let into = Track { bpm: 133.0, first: 31_000.0 };
        let mut rig = Rig::mixing(false, out, into, 1.0);
        let plan = plan(out, 4.0, 126.0, into, 1.0);
        let low_swap_ms = swap.map(|share| plan.fade_ms * share);
        let plan = AutomixPlan { low_swap_ms, ..plan };
        rig.engine.arm_mix(&plan).unwrap();
        assert_eq!(rig.pull().automix_id, 7);
        (rig, plan, out.beat(4.0) as u64)
    }

    /// The share of the fade after which the lows go over in these tests: on
    /// the 16th of its 32 beats.
    const SWAP: f64 = 0.5;

    /// A hand on the low kill of a deck's channel.
    fn kill_low(rig: &Rig, deck: Deck, killed: bool) {
        rig.engine.mixer().channels[deck.index()].set_kill(Band::Low, killed);
    }

    #[test]
    fn a_hand_on_the_crossfader_ends_the_fade_and_leaves_both_decks_playing() {
        let (mut rig, plan, _) = armed();
        rig.until("the mix starts", |now| now.automix_running);
        rig.until("some of it", |now| now.crossfade > 0.6);
        rig.engine.mixer().set_crossfade(0.3);
        let after = rig.pull();
        assert_eq!((after.automix_id, after.crossfade), (0, 0.3));
        let end = plan.entry_ms + plan.fade_ms + 200.0;
        let past = rig.until("past the end of the fade", |now| {
            now.b.position_frames as f64 * 1000.0 / f64::from(RATE) > end
        });
        assert!(past.a.playing && past.b.playing);
        assert_eq!(past.crossfade, 0.3);
    }

    #[test]
    fn a_tempo_set_by_hand_takes_that_deck_off_its_curve_and_the_mix_goes_on() {
        for changed in Deck::ALL {
            let sides = |now: &Snapshot| if changed == Deck::A { (now.a, now.b) } else { (now.b, now.a) };
            let (mut rig, _, _) = armed();
            rig.until("the mix starts", |now| now.automix_running);
            rig.until("some of it", |now| now.crossfade > 0.6);
            rig.engine.set_tempo(changed, 1.02);
            let after = rig.pull();
            let (by_hand, other) = sides(&after);
            assert_eq!((by_hand.tempo, by_hand.ramping), (1.02, false), "{changed:?}");
            assert!(other.ramping, "{changed:?} took the other deck off its curve");
            assert_eq!((after.automix_id, after.automix_running), (7, true), "{changed:?}");

            let over = rig.until("the mix ends", |now| now.automix_id == 0);
            assert_eq!(over.crossfade, 1.0, "{changed:?}");
            assert!(!over.a.playing && over.b.playing, "{changed:?}");
            let (by_hand, moved) = sides(&over);
            assert_eq!(by_hand.tempo, 1.02, "{changed:?}");
            assert!(moved.tempo > other.tempo + 0.01, "{changed:?} stopped the other deck's ramp");
        }
    }

    #[test]
    fn pausing_the_incoming_deck_ends_the_mix_and_the_outgoing_one_plays_on() {
        let (mut rig, _, _) = armed();
        rig.until("the mix starts", |now| now.automix_running);
        let before = rig.until("some of it", |now| now.crossfade > 0.6);
        rig.engine.pause(Deck::B);
        let after = rig.pull();
        assert_eq!((after.automix_id, after.automix_running), (0, false));
        assert!(after.a.playing && !after.b.playing);
        assert_eq!(after.crossfade, before.crossfade);
    }

    #[test]
    fn a_seek_back_on_the_incoming_deck_does_not_take_the_crossfader_back() {
        let (mut rig, _, _) = armed();
        rig.until("the mix starts", |now| now.automix_running);
        let before = rig.until("some of it", |now| now.crossfade > 0.6);
        rig.engine.seek_frames(Deck::B, 31_000);
        for _ in 0..20 {
            let now = rig.pull();
            assert!(now.b.playing && now.b.position_frames < before.b.position_frames, "{now:?}");
            assert_eq!((now.automix_id, now.crossfade), (7, before.crossfade));
        }
    }

    #[test]
    fn a_mix_taken_back_before_its_start_never_starts() {
        let (mut rig, _, start) = armed();
        rig.engine.cancel_mix();
        let after = rig.pull();
        assert_eq!((after.automix_id, after.automix_running), (0, false));
        let past = rig.until("past the start", |now| now.a.position_frames > start + 44_100);
        assert!(past.a.playing && !past.b.playing);
        assert_eq!((past.a.tempo, past.a.ramping), (1.0, false), "the tempo went on without the mix");
        assert_eq!(past.crossfade, 0.5);
    }

    #[test]
    fn a_mix_taken_back_while_it_runs_is_finished() {
        let (mut rig, plan, _) = armed();
        rig.until("the mix starts", |now| now.automix_running);
        rig.engine.cancel_mix();
        // Nor is it replaced.
        rig.engine.arm_mix(&AutomixPlan { id: 9, ..plan }).unwrap();
        assert_eq!(rig.pull().automix_id, 7);
        let over = rig.until("the mix ends", |now| now.automix_id == 0);
        assert!(!over.a.playing && over.b.playing);
        assert_eq!(over.crossfade, 1.0);
    }

    #[test]
    fn a_mix_is_let_go_when_a_deck_is_no_longer_what_it_was_planned_for() {
        type Change = fn(&Rig);
        let changes: [(&str, Change); 5] = [
            ("a load on the incoming deck", |rig| {
                rig.load(Deck::B, 5, Track { bpm: 120.0, first: 5_000.0 }, 20, 1.0);
            }),
            ("a seek on the incoming deck", |rig| rig.engine.seek_frames(Deck::B, 90_000)),
            ("the incoming deck started by hand", |rig| rig.engine.play(Deck::B)),
            ("a tempo on the outgoing deck", |rig| rig.engine.set_tempo(Deck::A, 1.02)),
            ("a seek past the start", |rig| rig.engine.seek_frames(Deck::A, 150_000)),
        ];
        for (what, change) in changes {
            let (mut rig, plan, start) = armed();
            change(&rig);
            let after = rig.until(what, |now| now.a.position_frames > start + 22_050);
            assert_eq!((after.automix_id, after.automix_running), (0, false), "{what}");
            assert_eq!(after.crossfade, 0.5, "{what}");
            assert!(after.a.playing, "{what}");
            // And a plan for a load that is gone is not taken either.
            if after.b.load_id != plan.to_load {
                rig.engine.arm_mix(&plan).unwrap();
                assert_eq!(rig.engine.snapshot().automix_id, 0);
            }
        }
    }

    #[test]
    fn a_new_plan_replaces_one_that_has_not_started() {
        let (mut rig, plan, start) = armed();
        // One that waits for the end of the track, with no tempo of its own
        // for the outgoing deck: the bend of the first plan is taken back.
        let entry_ms = 1_500.0;
        rig.engine
            .arm_mix(&AutomixPlan {
                id: 8,
                start_ms: None,
                entry_ms,
                fade_ms: 0.0,
                from_curve: Vec::new(),
                to_curve: vec![(entry_ms, 1.0)],
                ..plan
            })
            .unwrap();
        let waiting = rig.until("past the first start", |now| now.a.position_frames > start + 44_100);
        assert_eq!((waiting.automix_id, waiting.automix_running, waiting.b.playing), (8, false, false));
        assert_eq!((waiting.a.tempo, waiting.a.ramping, waiting.crossfade), (1.0, false, 0.5));

        // The last sound of the one track is the first of the other's.
        let after = rig.until("the end of the track", |now| now.b.playing);
        assert!(!after.a.playing && after.a.played_out);
        assert_eq!((after.crossfade, after.automix_id), (1.0, 0));
        assert_eq!(after.b.tempo, 1.0);
    }

    #[test]
    fn a_mix_swaps_the_lows_on_its_way_and_leaves_the_incoming_one_on() {
        for before in [[false, false], [true, false], [false, true], [true, true]] {
            let (mut rig, plan, _) = armed_with(Some(SWAP));
            for (deck, killed) in Deck::ALL.into_iter().zip(before) {
                kill_low(&rig, deck, killed);
            }
            // Armed: the mix has touched nothing.
            assert_eq!(rig.pull().low_kill, before);

            // From the chunk it starts in the incoming deck has no low, and
            // the outgoing one has what it had.
            let started = rig.until("the mix starts", |now| now.automix_running);
            assert_eq!(started.low_kill, [before[0], true], "{before:?}");

            // They change over on the 16th beat and not before. That is seen
            // in the chunk after the one that reached the place, and read
            // here a chunk later still.
            let swapped = rig.until("the lows go over", |now| now.low_kill != started.low_kill || now.automix_id == 0);
            assert_eq!((swapped.automix_id, swapped.low_kill), (7, [true, false]), "{before:?}");
            let place = (plan.entry_ms + plan.fade_ms * SWAP) * f64::from(RATE) / 1000.0;
            let late = swapped.b.position_frames as f64 - place;
            assert!((0.0..1_024.0).contains(&late), "{before:?}: the lows went over {late} frames past the place");

            // So they stay to the end of the fade. Then the outgoing one is
            // as it was before the mix, and the incoming one stays on: a kill
            // it had before the mix does not come back under the track that
            // plays on.
            let over = rig.until("the mix ends", |now| now.low_kill != [true, false] || now.automix_id == 0);
            assert_eq!((over.automix_id, over.low_kill), (0, [before[0], false]), "{before:?}");
            assert!(!over.a.playing && over.b.playing, "{before:?}");
        }
    }

    /// Every second mix of a queue goes this way. Deck A is the incoming one
    /// here, and the first of the two to be killed.
    #[test]
    fn a_mix_from_deck_b_to_deck_a_swaps_the_lows_the_other_way_round() {
        let out = Track { bpm: 126.0, first: 13_000.0 };
        let into = Track { bpm: 133.0, first: 31_000.0 };
        let mut rig = Rig::new(false);
        rig.load(Deck::B, 1, out, 44, 1.0);
        rig.load(Deck::A, 2, into, 80, 1.0);
        rig.engine.play(Deck::B);
        rig.pull();
        let plan = plan(out, 4.0, 126.0, into, 1.0);
        let place = (plan.entry_ms + plan.fade_ms * SWAP) * f64::from(RATE) / 1000.0;
        rig.engine
            .arm_mix(&AutomixPlan { from: Deck::B, low_swap_ms: Some(plan.fade_ms * SWAP), ..plan })
            .unwrap();

        let started = rig.until("the mix starts", |now| now.automix_running);
        assert_eq!(started.low_kill, [true, false]);
        let swapped = rig.until("the lows go over", |now| now.low_kill != [true, false] || now.automix_id == 0);
        assert_eq!((swapped.automix_id, swapped.low_kill), (7, [false, true]));
        let late = swapped.a.position_frames as f64 - place;
        assert!((0.0..1_024.0).contains(&late), "the lows went over {late} frames past the place");
        let over = rig.until("the mix ends", |now| now.low_kill != [false, true] || now.automix_id == 0);
        assert_eq!((over.automix_id, over.low_kill, over.crossfade), (0, [false, false], 0.0));
        assert!(over.a.playing && !over.b.playing);
    }

    /// A plan may have the lows go over as late as on the last frame of its
    /// fade, which the mix reaches in the chunk that ends it.
    #[test]
    fn lows_that_go_over_at_the_end_of_the_fade_leave_the_incoming_one_on_as_well() {
        let (mut rig, _, _) = armed_with(Some(1.0));
        kill_low(&rig, Deck::B, true);
        let over = rig.through();
        assert_eq!(over.low_kill, [false, false]);
        assert!(!over.a.playing && over.b.playing);
    }

    /// Both decks play one low tone instead of clicks, the outgoing one on the
    /// left and the incoming one on the right, so that what a kill takes away
    /// is in the output.
    #[test]
    fn the_bass_of_the_incoming_deck_is_not_heard_before_the_lows_go_over_nor_the_other_after_it() {
        /// A tenth of a second: six rounds of the tone.
        const SPAN: usize = 4_410;
        let out = Track { bpm: 120.0, first: 13_001.0 };
        let into = Track { bpm: 120.0, first: 20_000.0 };
        let mut rig = Rig::new(false);
        for (deck, load, track, beats) in [(Deck::A, 1, out, 44), (Deck::B, 2, into, 80)] {
            let path = rig.dir.path().join(format!("{load}.wav"));
            track.write_bass(&path, beats, deck == Deck::B);
            rig.engine.load_as(deck, &path, load);
            rig.sync();
        }
        rig.engine.play(Deck::A);
        rig.pull();
        let plan = plan(out, 4.0, 120.0, into, 1.0);
        rig.engine.arm_mix(&AutomixPlan { low_swap_ms: Some(plan.fade_ms * SWAP), ..plan }).unwrap();

        rig.until("the mix starts", |now| now.automix_running);
        // The chunk that has the first frame of the incoming deck in it.
        let start = rig.heard[1].len() - 512;
        rig.until("the lows go over", |now| now.low_kill == [true, false]);
        let swap = rig.heard[0].len();
        // Long enough for both strips to have walked to where they were sent.
        for _ in 0..40 {
            rig.pull();
        }
        let end = rig.heard[0].len();
        let loudest = |side: usize, from: usize| {
            rig.heard[side][from..from + SPAN].iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
        };
        let (early, late) = (loudest(1, start), loudest(1, end - SPAN));
        let (before, after) = (loudest(0, swap - 512 - SPAN), loudest(0, end - SPAN));
        assert!(late > 0.3 && before > 0.15, "there was no bass to kill: {late} and {before}");
        // A kill leaves a twentieth of a band. A strip that walked to the
        // kill under the first sound of the deck would let six tenths through.
        assert!(early < late * 0.2, "the incoming bass came in at {early}, of {late}");
        assert!(after < before * 0.2, "the outgoing bass stayed at {after}, of {before}");
    }

    #[test]
    fn a_low_kill_moved_by_hand_is_left_to_that_hand_and_the_fade_goes_on() {
        // Killed by hand, where the mix would have had each switched on at
        // its end.
        let (mut rig, _, _) = armed_with(Some(SWAP));
        rig.until("the mix starts", |now| now.automix_running);
        kill_low(&rig, Deck::A, true);
        let swapped = rig.until("the lows go over", |now| !now.low_kill[1] || now.automix_id == 0);
        assert_eq!((swapped.automix_id, swapped.low_kill), (7, [true, false]));
        kill_low(&rig, Deck::B, true);
        let over = rig.until("the mix ends", |now| now.automix_id == 0);
        assert_eq!((over.low_kill, over.crossfade), ([true, true], 1.0));
        assert!(!over.a.playing && over.b.playing);

        // Switched back on by hand, where the mix has each killed.
        let (mut rig, _, _) = armed_with(Some(SWAP));
        rig.until("the mix starts", |now| now.automix_running);
        kill_low(&rig, Deck::B, false);
        let swapped = rig.until("the lows go over", |now| now.low_kill != [false, false] || now.automix_id == 0);
        assert_eq!((swapped.automix_id, swapped.low_kill), (7, [true, false]), "the incoming low was killed again");
        kill_low(&rig, Deck::A, false);
        let over = rig.until("the mix ends", |now| now.low_kill != [false, false] || now.automix_id == 0);
        assert_eq!((over.automix_id, over.low_kill, over.crossfade), (0, [false, false], 1.0));
        assert!(!over.a.playing && over.b.playing);
    }

    #[test]
    fn a_mix_that_ends_early_puts_the_outgoing_low_back_and_the_incoming_one_only_before_the_swap() {
        type End = fn(&Rig);
        let ends: [(&str, End); 3] = [
            ("a hand on the crossfader", |rig| rig.engine.mixer().set_crossfade(0.3)),
            ("the incoming deck paused", |rig| rig.engine.pause(Deck::B)),
            ("a load on the incoming deck", |rig| {
                rig.load(Deck::B, 5, Track { bpm: 120.0, first: 5_000.0 }, 20, 1.0);
            }),
        ];
        for (what, end) in ends {
            // Nothing killed before the mix, and both.
            for before in [[false, false], [true, true]] {
                // Before the lows have gone over both go back to what they
                // were. After it the outgoing one does, and the incoming one
                // stays on.
                for (lows, after) in [([before[0], true], before), ([true, false], [before[0], false])] {
                    let (mut rig, _, _) = armed_with(Some(SWAP));
                    for (deck, killed) in Deck::ALL.into_iter().zip(before) {
                        kill_low(&rig, deck, killed);
                    }
                    rig.until("the mix has the lows", |now| now.automix_running && now.low_kill == lows);
                    end(&rig);
                    let ended = rig.pull();
                    assert_eq!((ended.automix_id, ended.low_kill), (0, after), "{what}, {before:?} from {lows:?}");
                    assert!(ended.a.playing, "{what}, {before:?} from {lows:?}");
                }
            }
        }
    }

    #[test]
    fn a_mix_that_leaves_the_lows_alone_and_one_taken_back_before_its_start_touch_no_kill() {
        // No swap in the plan: a kill that was on stays on, and none comes on.
        let lows = [true, false];
        let (mut rig, _, _) = armed();
        kill_low(&rig, Deck::A, true);
        let started = rig.until("the mix starts", |now| now.automix_running || now.low_kill != lows);
        assert_eq!(started.low_kill, lows);
        let over = rig.until("the mix ends", |now| now.automix_id == 0 || now.low_kill != lows);
        assert_eq!((over.automix_id, over.low_kill), (0, lows));

        // A swap in the plan, and the mix taken back before it starts.
        let (mut rig, _, start) = armed_with(Some(SWAP));
        rig.engine.cancel_mix();
        let past = rig.until("past the start", |now| {
            now.a.position_frames > start + 44_100 || now.low_kill != [false, false]
        });
        assert_eq!(past.low_kill, [false, false]);
        assert!(past.a.playing && !past.b.playing);
    }

    #[test]
    fn a_plan_that_makes_no_sense_is_refused() {
        type Spoil = fn(&mut AutomixPlan);
        let good = plan(Track { bpm: 126.0, first: 0.0 }, 4.0, 126.0, Track { bpm: 133.0, first: 0.0 }, 1.0);
        assert_eq!(good.check(), Ok(()));
        let bad: [(&str, Spoil); 12] = [
            ("no id", |plan| plan.id = 0),
            ("no outgoing load", |plan| plan.from_load = 0),
            ("no incoming load", |plan| plan.to_load = 0),
            ("a start that is not a number", |plan| plan.start_ms = Some(f64::NAN)),
            ("an entry before the track", |plan| plan.entry_ms = -1.0),
            ("an endless fade", |plan| plan.fade_ms = f64::INFINITY),
            ("no incoming curve", |plan| plan.to_curve.clear()),
            ("a point nowhere", |plan| plan.to_curve[0].0 = f64::NAN),
            ("a tempo that is not a number", |plan| plan.from_curve[0].1 = f32::NAN),
            ("a tempo past what a deck plays", |plan| plan.to_curve[1].1 = 2.5),
            ("points in the wrong order", |plan| plan.from_curve.reverse()),
            ("too many points", |plan| plan.from_curve = vec![(0.0, 1.0); MAX_POINTS + 1]),
        ];
        for (what, spoil) in bad {
            let mut plan = good.clone();
            spoil(&mut plan);
            assert!(plan.check().is_err(), "{what} was let through");
        }
    }

    #[test]
    fn a_plan_whose_lows_go_over_outside_its_fade_is_refused() {
        let good = plan(Track { bpm: 126.0, first: 0.0 }, 4.0, 126.0, Track { bpm: 133.0, first: 0.0 }, 1.0);
        let with = |swap: f64| AutomixPlan { low_swap_ms: Some(swap), ..good.clone() }.check();
        // From the entry to the end of the fade, both of them counted in.
        for swap in [0.0, good.fade_ms / 2.0, good.fade_ms] {
            assert_eq!(with(swap), Ok(()), "{swap} was refused");
        }
        for swap in [f64::NAN, -1.0, f64::INFINITY, MAX_MS + 1.0, good.fade_ms + 1.0] {
            assert!(with(swap).is_err(), "{swap} was let through");
        }
        // And a jump has no room for one past its entry.
        let jump = AutomixPlan { fade_ms: 0.0, low_swap_ms: Some(1.0), ..good };
        assert!(jump.check().is_err());
    }

    #[test]
    fn a_curve_is_straight_between_its_points_and_flat_outside_them() {
        let mut curve = TempoCurve::new(vec![(100.0, 1.0), (200.0, 1.5), (200.0, 1.25), (300.0, 1.0)]).unwrap();
        for (frame, tempo) in [(0.0, 1.0), (150.0, 1.25), (200.0, 1.25), (250.0, 1.125), (300.0, 1.0), (900.0, 1.0)] {
            assert_eq!(curve.at(frame), tempo, "at {frame}");
        }
        assert_eq!((curve.next_step(150.0), curve.next_step(200.0), curve.end()), (Some(200.0), None, 300.0));
        curve.cut(150.0);
        assert_eq!((curve.end(), curve.at(120.0), curve.at(900.0)), (150.0, 1.1, 1.25));
        assert_eq!(TempoCurve::new(Vec::new()), None);
    }
}
