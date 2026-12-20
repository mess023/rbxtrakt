//! How long a track builds up before its first drop, as a share of its
//! length.
//!
//! An RBXport-only order for the browser's Preview column, which rekordbox
//! does not sort by: the tracks with no drop at all and the longest build-ups
//! at one end, the tracks that start at full strength at the other.
//!
//! The build-up is everything before the beat starts, and a track without a
//! beat is build-up from start to end. [`Buildup::with_beat`] finds the beat
//! in the colour detail (`PWV5` in the `.EXT` analysis file, 150 entries a
//! second): the detail's height times its red, with a half-second moving
//! mean taken off, is scored in four-second windows by how much more it
//! repeats one, two or four beats later than half that lag later. The beat
//! has started at the first eight seconds in which most windows score high
//! and the 1,200-column colour overview (`PWV4`) is loud there: at least
//! half the track's loud level. It is a port of the reference definition the
//! rule was calibrated with, in `f64` with the same operations in the same
//! order, apart from the beat score, which may differ slightly from numpy's:
//! in the last bits as a rule, and in near-silent windows by up to about
//! 0.05, where the score divides by little more than its 1e-9 floor.
//!
//! An analysis without a usable detail, or a track without a tempo, falls
//! back to [`Buildup::of`], which reads the overview alone: each column is
//! weighed by its height times its share of red, and the drop is where that
//! level first holds at most of the track's loud level.
//!
//! This crate does not read analysis files. The app reads each track's
//! waveforms and hands the outcome in ([`Library::buildup_or_read`]), once
//! per library snapshot and only when the browser sorts by the column.

use std::collections::HashMap;

use crate::{Library, Row};

/// The level is averaged over this many seconds,
const SMOOTH_S: f64 = 4.0;
/// and must be held this long to count as the drop (overview alone).
const HOLD_S: f64 = 4.0;
/// The track's loud level is this percentile of its averaged level.
const PCT: usize = 90;
/// The drop is where the level reaches this share of the loud level
/// (overview alone).
const DROP_SHARE: f64 = 0.80;
/// A track whose loud level is below this has no drop (overview alone).
const NO_DROP: f64 = 0.20;
/// Bytes per column of a `PWV4` overview: height, two unused, red, green,
/// blue.
const STRIDE: usize = 6;

/// Entries a second of a `PWV5` detail, two bytes each.
const RATE: f64 = 150.0;
/// A moving mean over this many seconds is taken off the detail,
const HIGHPASS_S: f64 = 0.5;
/// which is then scored in windows this many seconds long,
const WIN_S: f64 = 4.0;
/// one every this many seconds,
const HOP_S: f64 = 0.5;
/// at lags of one, two and four beats.
const TEMPO_FACTORS: [f64; 3] = [1.0, 0.5, 0.25];
/// A window that scores at least this is on the beat,
const BEAT: f64 = 0.45;
/// and loud when the overview's level there is at least this share of the
/// loud level.
const LOUD: f64 = 0.5;
/// The beat has started at the first stretch this many seconds long
const BEAT_HOLD_S: f64 = 8.0;
/// in which at least this share of the windows are on the beat and loud.
const KEEP: f64 = 0.8;

/// What the rule made of one track.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Buildup {
    /// No usable overview: no analysis, no `.EXT`, no `PWV4` or an empty
    /// one, or a track without a length.
    #[default]
    NotAnalysed,
    /// The first drop is `percent` of the way through the track, in
    /// `[0, 100)`; `before` is the mean height, in `[0, 1]`, of the overview
    /// columns before it, 0 when there are none.
    Drop { percent: f64, before: f64 },
    /// No drop; `calm` is the track's loud level, lower for a calmer track.
    NoDrop { calm: f64 },
}

/// What the user says about one track's drop, over what the rule made of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropOverride {
    /// The track has no drop.
    NoDrop,
    /// The track drops `tenths` tenths of a second in.
    At { tenths: u32 },
}

/// The furthest a drop sorts, in percent: where the rule itself stops
/// (`fraction.min(0.999)`), so a time at the very end is the last drop.
const MAX_DROP_PERCENT: f64 = 99.9;

/// The linear-interpolated percentile `pct` of `values`, as numpy's default
/// computes it; 0 for no values.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "column counts stay far below 2^52, where an f64 is exact, and the rank is never negative"
)]
fn percentile(values: &[f64], pct: usize) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    let last = sorted.len().saturating_sub(1);
    let rank = (last * pct) as f64 / 100.0;
    let low = rank as usize;
    let high = (low + 1).min(last);
    let (Some(&at_low), Some(&at_high)) = (sorted.get(low), sorted.get(high)) else {
        return 0.0;
    };
    at_low + (at_high - at_low) * (rank - low as f64)
}

/// A `PWV4` overview read for the rule.
struct Overview<'a> {
    columns: Vec<&'a [u8]>,
    /// Each column's height times its share of red, averaged over
    /// [`SMOOTH_S`] centred.
    levels: Vec<f64>,
    /// The track's loud level: the [`PCT`] percentile of `levels`.
    reference: f64,
}

/// The overview's columns, levels and loud level; `None` for an empty
/// overview or a track without a length.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "column counts and sums stay far below 2^52, where an f64 is exact, and the casts saturate"
)]
fn overview(pwv4: &[u8], duration_sec: u32) -> Option<Overview<'_>> {
    let seconds = f64::from(duration_sec);
    let columns: Vec<&[u8]> = pwv4.chunks_exact(STRIDE).collect();
    let count = columns.len();
    if count == 0 || seconds <= 0.0 {
        return None;
    }
    let per_second = count as f64 / seconds;
    // Height times the share of red: thick and red is loud.
    let energy: Vec<f64> = columns
        .iter()
        .map(|&column| {
            let channel = |at: usize| column.get(at).map_or(0, |&byte| u16::from(byte));
            let (red, total) = (channel(3), channel(3) + channel(4) + channel(5));
            let share = if total == 0 { 0.0 } else { f64::from(red) / f64::from(total) };
            f64::from(channel(0)) / 127.0 * share
        })
        .collect();

    // A centred moving mean over `window` columns: `[i - window / 2,
    // i - window / 2 + window)`, clipped at both ends and always divided
    // by `window`, as numpy's same-size convolution pads with zeros.
    let window = ((SMOOTH_S * per_second) as usize).max(1);
    let prefix = running_sums(&energy);
    let sum_to = |column: usize| prefix.get(column).copied().unwrap_or(0.0);
    let levels: Vec<f64> = (0..count)
        .map(|column| {
            let from = column.saturating_sub(window / 2);
            let to = column.saturating_add(window - window / 2).min(count);
            (sum_to(to) - sum_to(from)) / window as f64
        })
        .collect();
    let reference = percentile(&levels, PCT);
    Some(Overview { columns, levels, reference })
}

/// 0 followed by the running sums of `values`, added in order as numpy's
/// `cumsum` adds them.
fn running_sums(values: &[f64]) -> Vec<f64> {
    let mut prefix = Vec::with_capacity(values.len() + 1);
    let mut sum = 0.0;
    prefix.push(sum);
    for &value in values {
        sum += value;
        prefix.push(sum);
    }
    prefix
}

/// The mean height, in `[0, 1]`, of the first `drop` columns; 0 for none.
/// The heights are summed as integers.
#[allow(clippy::cast_precision_loss, reason = "column counts and height sums stay far below 2^52")]
fn before(columns: &[&[u8]], drop: usize) -> f64 {
    if drop == 0 {
        return 0.0;
    }
    let total: u64 = columns.iter().take(drop).map(|column| u64::from(column.first().copied().unwrap_or(0))).sum();
    total as f64 / 127.0 / drop as f64
}

/// The sum of `values` over each window `[start, start + width)`, clipped
/// at the end, for `start` = 0, `hop`, 2 `hop`, ... below
/// `max(1, values.len() - width)`, as differences of the running sums.
fn window_sums(values: &[f64], width: usize, hop: usize) -> Vec<f64> {
    let prefix = running_sums(values);
    let sum_to = |at: usize| prefix.get(at).copied().unwrap_or(0.0);
    let end = values.len().saturating_sub(width).max(1);
    (0..end).step_by(hop).map(|start| sum_to(start.saturating_add(width).min(values.len())) - sum_to(start)).collect()
}

/// Each `signal[t]` times `signal[t + lag]`, the latter linearly
/// interpolated between its two neighbours and 0 where `t + lag + 1`
/// reaches the end.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the lag is positive and far below 2^52; the cast truncates as the reference's int() does"
)]
fn lagged(signal: &[f64], lag: f64) -> Vec<f64> {
    let whole = lag as usize;
    let part = lag - whole as f64;
    let rest = signal.get(whole..).unwrap_or_default();
    let ahead = rest.iter().zip(rest.iter().skip(1)).map(|(&now, &next)| now * (1.0 - part) + next * part);
    signal.iter().zip(ahead.chain(std::iter::repeat(0.0))).map(|(&value, shifted)| value * shifted).collect()
}

/// The beat score of each window of the `PWV5` detail at `bpm`, or `None`
/// when no lag fits the tempo.
///
/// The score is how much more the signal repeats one lag later than half a
/// lag later, as a share of its energy in the window; the highest over the
/// lags of one, two and four beats, leaving out a lag below 4 entries or
/// longer than half a window.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "entry counts stay far below 2^52, and the constants' products are whole and positive"
)]
fn beat_line(pwv5: &[u8], bpm: f64) -> Option<Vec<f64>> {
    // Height times red of each entry, a big-endian u16: red in bits 15..13,
    // height in bits 6..2.
    let raw: Vec<f64> = pwv5
        .chunks_exact(2)
        .map(|entry| {
            let value = <[u8; 2]>::try_from(entry).map_or(0, u16::from_be_bytes);
            f64::from(((value >> 2) & 0x1F) * ((value >> 13) & 0x7))
        })
        .collect();
    // Take off the centred moving mean over `width` entries, as numpy's
    // same-size convolution makes it for an odd width: entry i averages
    // `[i - width / 2, i + width / 2]`, clipped at both ends and always
    // divided by `width`. (For a detail shorter than `width`, which no
    // track has, numpy would return another length; this keeps the rule.)
    let width = (RATE * HIGHPASS_S) as usize;
    let half = (width - 1) / 2;
    let prefix = running_sums(&raw);
    let sum_to = |at: usize| prefix.get(at).copied().unwrap_or(0.0);
    let signal: Vec<f64> = raw
        .iter()
        .enumerate()
        .map(|(at, &value)| {
            let from = at.saturating_sub(width - 1 - half);
            let to = at.saturating_add(half + 1).min(raw.len());
            value - (sum_to(to) - sum_to(from)) / width as f64
        })
        .collect();

    let (window, hop) = ((WIN_S * RATE) as usize, (HOP_S * RATE) as usize);
    let squares: Vec<f64> = signal.iter().map(|&value| value * value).collect();
    let energy: Vec<f64> = window_sums(&squares, window, hop).into_iter().map(|sum| sum + 1e-9).collect();
    TEMPO_FACTORS
        .iter()
        .filter_map(|&factor| {
            let lag = RATE * 60.0 / (bpm * factor);
            if lag < 4.0 || 2.0 * lag > window as f64 {
                return None;
            }
            let on = window_sums(&lagged(&signal, lag), window, hop);
            let off = window_sums(&lagged(&signal, lag / 2.0), window, hop);
            Some(on.iter().zip(&off).zip(&energy).map(|((&repeat, &offbeat), &total)| (repeat - offbeat) / total).collect::<Vec<f64>>())
        })
        .reduce(|best, score| best.into_iter().zip(score).map(|(best, score)| best.max(score)).collect())
}

impl Buildup {
    /// The outcome for a `PWV4` overview, the `PWV5` detail of the same
    /// analysis, the track's length in seconds and its tempo in beats a
    /// minute: the build-up is everything before the beat starts, and a
    /// track without a beat has no drop.
    ///
    /// Without a usable detail (an empty one, no tempo, or a tempo none of
    /// the lags fits) it is [`Buildup::of`]'s outcome, from the overview
    /// alone. An empty overview, or a track without a length, is not
    /// analysed.
    #[must_use]
    pub fn with_beat(pwv4: &[u8], pwv5: &[u8], duration_sec: u32, bpm: f64) -> Self {
        Self::beat_start(pwv4, pwv5, duration_sec, bpm).unwrap_or_else(|| Self::of(pwv4, duration_sec))
    }

    /// [`Buildup::with_beat`]'s outcome, `None` where it falls back.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "window and column counts stay far below 2^52, and the shares are never negative"
    )]
    fn beat_start(pwv4: &[u8], pwv5: &[u8], duration_sec: u32, bpm: f64) -> Option<Self> {
        let Some(Overview { columns, levels, reference }) = overview(pwv4, duration_sec) else {
            return Some(Self::NotAnalysed);
        };
        // A tempo that is not a number falls back too.
        if pwv5.len() < 2 || bpm.is_nan() || bpm <= 0.0 {
            return None;
        }
        let line = beat_line(pwv5, bpm)?;
        let count = columns.len();
        let detail_seconds = (pwv5.len() / 2) as f64 / RATE;
        // Each window on the beat and loud: the overview's level at the
        // column where the window starts.
        let on_beat: Vec<bool> = line
            .iter()
            .enumerate()
            .map(|(window, &score)| {
                let column = ((window as f64 * HOP_S / detail_seconds * count as f64) as usize).min(count - 1);
                let loud = reference > 0.0 && levels.get(column).is_some_and(|&level| level >= LOUD * reference);
                score >= BEAT && loud
            })
            .collect();
        // The first window on the beat that starts `hold` windows of which
        // at least `need` are.
        let hold = ((BEAT_HOLD_S / HOP_S) as usize).max(1);
        let need = (KEEP * hold as f64).ceil() as usize;
        let start = on_beat
            .windows(hold)
            .position(|run| run.first() == Some(&true) && run.iter().filter(|&&on| on).count() >= need);
        Some(match start {
            Some(window) => {
                let fraction = (window as f64 * HOP_S / detail_seconds).min(0.999);
                let drop = (fraction * count as f64) as usize;
                Self::Drop { percent: fraction * 100.0, before: before(&columns, drop) }
            }
            None => Self::NoDrop { calm: reference },
        })
    }

    /// The outcome for a `PWV4` overview and the track's length in seconds,
    /// from the overview alone: what [`Buildup::with_beat`] falls back to.
    /// An empty overview, or a track without a length, is not analysed.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "column counts stay far below 2^52, where an f64 is exact, and the casts saturate"
    )]
    pub fn of(pwv4: &[u8], duration_sec: u32) -> Self {
        let Some(Overview { columns, levels, reference }) = overview(pwv4, duration_sec) else {
            return Self::NotAnalysed;
        };
        if reference < NO_DROP {
            return Self::NoDrop { calm: reference };
        }
        let count = columns.len();
        let per_second = count as f64 / f64::from(duration_sec);
        // The first run of `hold` columns at the drop level, or else the
        // first column at it. There always is one: the reference is at most
        // the highest level.
        let hold = ((HOLD_S * per_second) as usize).max(1);
        let level = DROP_SHARE * reference;
        let (mut found, mut run, mut first) = (None, 0_usize, None);
        for (column, &value) in levels.iter().enumerate() {
            if value >= level {
                first = first.or(Some(column));
                run += 1;
                if run >= hold {
                    found = Some(column + 1 - hold);
                    break;
                }
            } else {
                run = 0;
            }
        }
        let drop = found.or(first).unwrap_or(0);
        // The window and the hold stay in seconds; only the length that
        // sorts is a share of the overview, so short and long tracks compare
        // by how much of the waveform builds up.
        Self::Drop { percent: drop as f64 * 100.0 / count as f64, before: before(&columns, drop) }
    }

    /// The outcome under a hand correction, for a track `length_sec` long.
    ///
    /// No drop keeps the calm the rule found, or 0 when it found none; a time
    /// becomes a drop at its share of the length (at most 99.9 percent),
    /// keeping the build-up thickness the rule found, or 0 when it found no
    /// drop. A track without a length has no share to compute, so it keeps
    /// the outcome it has.
    #[must_use]
    pub fn overridden(self, correction: Option<DropOverride>, length_sec: u32) -> Self {
        let Some(correction) = correction.filter(|_| length_sec > 0) else {
            return self;
        };
        match correction {
            DropOverride::NoDrop => Self::NoDrop { calm: if let Self::NoDrop { calm } = self { calm } else { 0.0 } },
            DropOverride::At { tenths } => {
                let percent = (f64::from(tenths) / (f64::from(length_sec) * 10.0) * 100.0).min(MAX_DROP_PERCENT);
                Self::Drop { percent, before: if let Self::Drop { before, .. } = self { before } else { 0.0 } }
            }
        }
    }

    /// The outcome's place under the Preview column, ascending: not
    /// analysed, then by the whole percent of build-up (half to even), the
    /// thickest build-up first among equal percents, then no drop, the
    /// calmest last. The header's first click shows it reversed.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "build-ups are never negative, and the cast saturates"
    )]
    pub(crate) fn sort_key(self) -> (u8, u64, u64) {
        // `before` and `calm` are never negative, so their bits order as
        // the numbers do, and subtracting them from the maximum reverses it.
        match self {
            Self::NotAnalysed => (0, 0, 0),
            Self::Drop { percent, before } => (1, percent.round_ties_even() as u64, u64::MAX - before.to_bits()),
            Self::NoDrop { calm } => (2, u64::MAX - calm.to_bits(), 0),
        }
    }
}

impl Library {
    /// Every track's build-up outcome, read with `read` the first time this
    /// snapshot is asked and kept for its life. `read` is called once for
    /// each row, on worker threads for a large library, and concurrent
    /// callers wait for the one read.
    pub fn buildup_or_read(&self, read: impl Fn(Row) -> Buildup + Sync) -> &[Buildup] {
        self.buildup.get_or_init(|| {
            crate::file_time::read_rows(self.count, "buildup", |rows| {
                rows.map(|row| read(Row::try_from(row).unwrap_or(Row::MAX))).collect()
            })
        })
    }

    /// The build-up outcomes, once [`Library::buildup_or_read`] has read
    /// them for this snapshot.
    #[must_use]
    pub fn buildup(&self) -> Option<&[Buildup]> {
        self.buildup.get().map(Vec::as_slice)
    }

    /// The outcome the Preview column sorts a row by: what the rule made of
    /// it, under the hand correction it has ([`Library::set_drop_overrides`]).
    /// Not analysed for every row until the outcomes are read.
    #[must_use]
    pub fn effective_buildup(&self, row: Row) -> Buildup {
        let Some(computed) = self.buildup().and_then(|all| all.get(row as usize)).copied() else {
            return Buildup::NotAnalysed;
        };
        computed.overridden(self.drop_overrides.get(&row).copied(), self.length_sec.get(row as usize).copied().unwrap_or(0))
    }

    /// A row's place under the Preview column ([`Buildup::sort_key`] of
    /// [`Library::effective_buildup`]).
    pub(crate) fn buildup_key(&self, row: Row) -> (u8, u64, u64) {
        self.effective_buildup(row).sort_key()
    }

    /// Replaces the hand corrections, by track id; ids the library does not
    /// hold are dropped. The Preview rank is built again on the next sort by
    /// it, and only when the corrections changed. [`Library::buildup`] keeps
    /// returning what the rule made of each track.
    pub fn set_drop_overrides(&mut self, overrides: &HashMap<u64, DropOverride>) {
        let by_row: HashMap<Row, DropOverride> =
            overrides.iter().filter_map(|(&id, &correction)| Some((self.row_of_id(id)?, correction))).collect();
        if by_row != self.drop_overrides {
            self.drop_overrides = by_row;
            self.buildup_rank = std::sync::OnceLock::new();
        }
    }

    /// The sort order under the Preview column, built on the first sort by
    /// it; `None` until the outcomes are read, which leaves a sort by it in
    /// the view's own order.
    pub(crate) fn buildup_rank(&self) -> Option<&[u32]> {
        self.buildup()
            .map(|_| self.buildup_rank.get_or_init(|| self.column_rank(crate::SortColumn::Buildup)).as_slice())
    }
}

#[cfg(test)]
#[allow(clippy::pedantic, clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    const RED: (u8, u8, u8) = (200, 10, 0);
    const GREEN: (u8, u8, u8) = (10, 200, 10);
    const ORANGE: (u8, u8, u8) = (200, 100, 0);
    const BLUE: (u8, u8, u8) = (10, 10, 200);

    /// One run of an overview: `(columns, height, colour)`.
    type Segment = (usize, u8, (u8, u8, u8));

    /// A 1,200-column overview of runs of `(columns, height, colour)`.
    fn track(segments: &[Segment]) -> Vec<u8> {
        let pwv4: Vec<u8> = segments
            .iter()
            .flat_map(|&(count, height, (red, green, blue))| [height, 0, 0, red, green, blue].repeat(count))
            .collect();
        assert_eq!(pwv4.len(), 1200 * STRIDE);
        pwv4
    }

    fn drop_of(outcome: Buildup) -> Option<f64> {
        match outcome {
            Buildup::Drop { percent, .. } => Some(percent),
            _ => None,
        }
    }

    fn calm_of(outcome: Buildup) -> Option<f64> {
        match outcome {
            Buildup::NoDrop { calm } => Some(calm),
            _ => None,
        }
    }

    /// The reference definition's cases, unchanged, for a track of 300
    /// seconds: the overview-only rule the beat rule falls back to.
    #[test]
    fn the_reference_cases_hold_and_sort_as_the_reference_sorts_them() {
        let segments: [&[Segment]; 7] = [
            &[(1200, 120, RED)],
            &[(1200, 40, GREEN)],
            &[(1200, 120, GREEN)],
            &[(400, 40, GREEN), (800, 120, RED)],
            &[(240, 30, BLUE), (960, 120, RED)],
            &[(600, 60, ORANGE), (600, 125, RED)],
            &[(1200, 0, (0, 0, 0))],
        ];
        let got: Vec<Buildup> = segments.iter().map(|segments| Buildup::of(&track(segments), 300)).collect();
        // Percent of a 300-second track: 3 seconds are 1 percent.
        let percent = |seconds: f64| seconds * 100.0 / 300.0;
        // Zero padding halves the level at the very start: a hard kick
        // lands within the first half window, not exactly at 0.
        assert!(drop_of(got[0]).unwrap() < percent(SMOOTH_S / 2.0), "{:?}", got[0]);
        // Green, thin or thick, is no drop.
        assert!(calm_of(got[1]).unwrap() <= calm_of(got[2]).unwrap());
        // A step at 100, 60 and 150 seconds: the centred window puts the
        // crossing within a few seconds of it.
        assert!((drop_of(got[3]).unwrap() - percent(100.0)).abs() <= percent(3.0), "{:?}", got[3]);
        assert!((drop_of(got[4]).unwrap() - percent(60.0)).abs() <= percent(3.0), "{:?}", got[4]);
        assert!((drop_of(got[5]).unwrap() - percent(150.0)).abs() <= percent(3.0), "{:?}", got[5]);
        assert_eq!(calm_of(got[6]), Some(0.0), "silence");
        // No drop calmest first, then the longest build-up, the hard kick
        // last, as the header's first click shows them.
        let mut order: Vec<usize> = (0..got.len()).collect();
        order.sort_by_key(|&index| std::cmp::Reverse(got[index].sort_key()));
        assert_eq!(order, [6, 1, 2, 5, 3, 4, 0]);
    }

    #[test]
    fn an_empty_overview_or_a_track_without_a_length_is_not_analysed() {
        assert_eq!(Buildup::of(&[], 300), Buildup::NotAnalysed);
        assert_eq!(Buildup::of(&[120, 0, 0, 200, 10, 0][..5], 300), Buildup::NotAnalysed, "less than a column");
        assert_eq!(Buildup::of(&track(&[(1200, 120, RED)]), 0), Buildup::NotAnalysed);
        // One column of a whole track: the window and the hold are one
        // column, and the drop is at the start.
        assert_eq!(Buildup::of(&[120, 0, 0, 200, 10, 0], 300), Buildup::Drop { percent: 0.0, before: 0.0 });
    }

    #[test]
    fn the_same_share_of_a_short_and_a_long_track_is_the_same_build_up() {
        // A step a third of the way in, on a 150- and a 600-second track.
        let overview = track(&[(400, 40, GREEN), (800, 120, RED)]);
        let (short, long) = (Buildup::of(&overview, 150), Buildup::of(&overview, 600));
        assert!((drop_of(short).unwrap() - 100.0 / 3.0).abs() <= 1.0, "{short:?}");
        assert!((drop_of(long).unwrap() - 100.0 / 3.0).abs() <= 1.0, "{long:?}");
    }

    #[test]
    fn equal_whole_percents_order_by_how_thick_the_build_up_is() {
        let at = |percent: f64, before: f64| Buildup::Drop { percent, before };
        // Half rounds to even: 2.5 and 2.4 are both two percent, where the
        // thicker build-up sorts first.
        assert!(at(2.5, 0.9).sort_key() < at(2.4, 0.1).sort_key());
        assert!(at(3.5, 0.9).sort_key() > at(2.4, 0.1).sort_key(), "3.5 is four percent");
        assert!(at(0.0, 0.0).sort_key() > Buildup::NotAnalysed.sort_key());
        assert!(Buildup::NoDrop { calm: 0.9 }.sort_key() > at(99.9, 0.0).sort_key());
        assert!(Buildup::NoDrop { calm: 0.0 }.sort_key() > Buildup::NoDrop { calm: 0.1 }.sort_key(), "calmest last");
    }

    // The beat rule. Every input below is built exactly as the script that
    // ran the reference definition on it builds it (both are kept outside
    // the repository), and every expected outcome is what the reference
    // returned. Only the beat scores may differ from the reference's,
    // slightly: in near-silent windows by up to about 0.05, through the 1e-9
    // floor. None of these inputs has a score within 0.05 of the beat
    // threshold.

    /// The fixtures' track length in seconds.
    const SECONDS: u32 = 240;
    /// The overview of a track loud from the start: the first 30 columns
    /// louder still, so the zero-padded first level clears the loud gate by
    /// far instead of landing on it.
    const LOUD_START: &[Segment] = &[(30, 127, RED), (1170, 100, RED)];
    /// The overview of a track quiet for its first third: the level there is
    /// well below half the loud level.
    const QUIET_THEN_LOUD: &[Segment] = &[(400, 30, RED), (800, 100, RED)];
    /// The loud level of both overviews: the 100-high red columns.
    const CALM: f64 = 0.7499062617173422;

    /// Knuth's MMIX linear congruential generator, the top 31 bits of each
    /// state: the fixtures' noise.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
            self.0 >> 33
        }
    }

    /// One `PWV5` entry, big-endian, with green 3, blue 2 and the two low
    /// bits 1, which the rule has to mask away.
    fn entry(height: u64, red: u64) -> [u8; 2] {
        let value = (red << 13) | (3 << 10) | (2 << 7) | (height << 2) | 1;
        (value as u16).to_be_bytes()
    }

    /// `SECONDS` of noise at 150 entries a second; from `beat_from` seconds
    /// on, a kick of 10 entries on every beat at a whole `bpm`.
    fn detail(bpm: u64, beat_from: Option<u64>, seed: u64) -> Vec<u8> {
        let mut noise = Lcg(seed);
        let start = beat_from.map(|seconds| seconds * 150);
        (0..u64::from(SECONDS) * 150)
            .flat_map(|at| {
                let value = noise.next();
                let kick = start.is_some_and(|start| at >= start && (at * bpm) % 9000 < 10 * bpm);
                if kick { entry(28 + value % 4, 7) } else { entry(value % 12, 1 + (value >> 8) % 3) }
            })
            .collect()
    }

    /// A detail of one entry throughout: a held, beatless sound.
    fn constant() -> Vec<u8> {
        entry(20, 5).repeat(SECONDS as usize * 150)
    }

    #[test]
    fn the_fixture_detail_is_built_as_the_reference_script_builds_it() {
        let mut noise = Lcg(1);
        assert_eq!([noise.next(), noise.next(), noise.next()], [908_834_774, 1_093_944_153, 1_392_341_196]);
        let built = detail(120, Some(0), 1);
        assert_eq!(built.len(), 72_000);
        assert_eq!(built[..6], [237, 121, 237, 117, 237, 113]);
        assert_eq!(built[150..156], [237, 113, 237, 117, 237, 121]);
    }

    #[test]
    fn a_beat_from_the_start_has_no_build_up() {
        let outcome = Buildup::with_beat(&track(LOUD_START), &detail(120, Some(0), 1), SECONDS, 120.0);
        assert_eq!(outcome, Buildup::Drop { percent: 0.0, before: 0.0 });
    }

    #[test]
    fn a_beat_after_sixty_beatless_seconds_is_the_drop() {
        // At 128 BPM the one-beat lag is 70.3125 entries, between two. The
        // beat starts at 60 seconds, 25 percent; the window from 56.5 to
        // 60.5 seconds is the first that holds kicks, and already scores
        // high.
        let outcome = Buildup::with_beat(&track(LOUD_START), &detail(128, Some(60), 2), SECONDS, 128.0);
        assert_eq!(outcome, Buildup::Drop { percent: 23.541666666666668, before: 0.8100184285474954 });
    }

    #[test]
    fn a_quiet_beat_builds_up_until_the_track_turns_loud() {
        // The beat runs from the start, but the overview is loud only from
        // column 400, 80 seconds in; the window at 79.5 seconds is the
        // first whose column, 397, is loud.
        let outcome = Buildup::with_beat(&track(QUIET_THEN_LOUD), &detail(120, Some(0), 3), SECONDS, 120.0);
        assert_eq!(outcome, Buildup::Drop { percent: 33.125, before: 0.23622047244094488 });
    }

    #[test]
    fn a_loud_track_without_a_beat_is_all_build_up() {
        let noise = Buildup::with_beat(&track(LOUD_START), &detail(120, None, 4), SECONDS, 120.0);
        assert_eq!(noise, Buildup::NoDrop { calm: CALM });
        let held = Buildup::with_beat(&track(LOUD_START), &constant(), SECONDS, 120.0);
        assert_eq!(held, Buildup::NoDrop { calm: CALM });
    }

    #[test]
    fn without_a_usable_detail_or_tempo_the_overview_alone_decides() {
        let overview = track(QUIET_THEN_LOUD);
        let noise = detail(120, None, 6);
        // The beat rule finds no beat here; the overview alone finds a step.
        assert_eq!(Buildup::with_beat(&overview, &noise, SECONDS, 120.0), Buildup::NoDrop { calm: CALM });
        let alone = Buildup::of(&overview, SECONDS);
        assert!(drop_of(alone).is_some(), "{alone:?}");
        // No detail, less than an entry, no tempo, and tempos no lag fits:
        // below 30 BPM even the one-beat lag is longer than half a window,
        // above 9,000 the four-beat lag is shorter than 4 entries.
        for (detail, bpm) in [(&[][..], 120.0), (&[1][..], 120.0), (&noise[..], 0.0), (&noise[..], 20.0), (&noise[..], 9001.0)] {
            assert_eq!(Buildup::with_beat(&overview, detail, SECONDS, bpm), alone, "{} bytes at {bpm} BPM", detail.len());
        }
        // A guard of the port's own: the reference raises on a tempo that
        // is not a number.
        assert_eq!(Buildup::with_beat(&overview, &noise, SECONDS, f64::NAN), alone, "a tempo that is not a number");
        // And no overview, or no length, is not analysed, detail or not.
        assert_eq!(Buildup::with_beat(&[], &noise, SECONDS, 120.0), Buildup::NotAnalysed);
        assert_eq!(Buildup::with_beat(&overview, &noise, 0, 120.0), Buildup::NotAnalysed);
    }

    #[test]
    fn the_first_click_shows_beatless_tracks_first_and_a_beat_from_the_start_last() {
        let got = [
            Buildup::with_beat(&track(LOUD_START), &detail(120, Some(0), 1), SECONDS, 120.0),
            Buildup::with_beat(&track(LOUD_START), &detail(128, Some(60), 2), SECONDS, 128.0),
            Buildup::with_beat(&track(QUIET_THEN_LOUD), &detail(120, Some(0), 3), SECONDS, 120.0),
            Buildup::with_beat(&track(LOUD_START), &detail(120, None, 4), SECONDS, 120.0),
        ];
        let mut order: Vec<usize> = (0..got.len()).collect();
        order.sort_by_key(|&index| std::cmp::Reverse(got[index].sort_key()));
        assert_eq!(order, [3, 2, 1, 0]);
    }

    /// A library of tracks with the given lengths, whose build-up outcomes
    /// were read as `computed`.
    fn corrected(computed: &[Buildup], lengths: &[u32]) -> Library {
        let tracks: Vec<crate::testing::TestTrack> = lengths
            .iter()
            .enumerate()
            .map(|(row, &length_sec)| crate::testing::TestTrack { id: row as u64 + 1, length_sec, ..Default::default() })
            .collect();
        let library = crate::testing::library_from(&tracks);
        library.buildup_or_read(|row| computed[row as usize]);
        library
    }

    #[test]
    fn a_drop_time_becomes_a_share_of_the_length_and_keeps_the_thickness() {
        let rule = Buildup::Drop { percent: 10.0, before: 0.6 };
        // 50 seconds into a 200-second track is 25 percent.
        assert_eq!(rule.overridden(Some(DropOverride::At { tenths: 500 }), 200), Buildup::Drop { percent: 25.0, before: 0.6 });
        // A track the rule found no drop in has no thickness to keep.
        let calm = Buildup::NoDrop { calm: 0.4 };
        assert_eq!(calm.overridden(Some(DropOverride::At { tenths: 500 }), 200), Buildup::Drop { percent: 25.0, before: 0.0 });
        assert_eq!(Buildup::NotAnalysed.overridden(Some(DropOverride::At { tenths: 0 }), 200), Buildup::Drop { percent: 0.0, before: 0.0 });
    }

    #[test]
    fn no_drop_by_hand_keeps_the_calm_the_rule_found() {
        let none = Some(DropOverride::NoDrop);
        assert_eq!(Buildup::NoDrop { calm: 0.4 }.overridden(none, 200), Buildup::NoDrop { calm: 0.4 });
        assert_eq!(rule_drop().overridden(none, 200), Buildup::NoDrop { calm: 0.0 });
        assert_eq!(Buildup::NotAnalysed.overridden(none, 200), Buildup::NoDrop { calm: 0.0 });
    }

    fn rule_drop() -> Buildup {
        Buildup::Drop { percent: 10.0, before: 0.6 }
    }

    #[test]
    fn a_time_at_or_past_the_end_sorts_as_the_last_drop_and_a_track_without_length_ignores_overrides() {
        // The whole length is 100 percent, which stops at 99.9 as the rule's own drops do.
        let at_end = rule_drop().overridden(Some(DropOverride::At { tenths: 2000 }), 200);
        assert_eq!(at_end, Buildup::Drop { percent: 99.9, before: 0.6 });
        assert!(at_end.sort_key() < Buildup::NoDrop { calm: 0.0 }.sort_key());
        assert!(at_end.sort_key() > Buildup::Drop { percent: 99.0, before: 0.6 }.sort_key());
        // A time beyond the end does not pass it.
        assert_eq!(rule_drop().overridden(Some(DropOverride::At { tenths: 9_999 }), 200), at_end);
        // No length: nothing to take a share of.
        assert_eq!(rule_drop().overridden(Some(DropOverride::At { tenths: 500 }), 0), rule_drop());
        assert_eq!(rule_drop().overridden(Some(DropOverride::NoDrop), 0), rule_drop());
        assert_eq!(rule_drop().overridden(None, 200), rule_drop());
    }

    #[test]
    fn an_override_beats_the_computed_outcome_in_the_sort_key_and_reset_restores_it() {
        // Row 0 drops at 10 percent by the rule, row 1 at 50, row 2 has no drop.
        let computed = [Buildup::Drop { percent: 10.0, before: 0.5 }, Buildup::Drop { percent: 50.0, before: 0.5 }, Buildup::NoDrop { calm: 0.3 }];
        let mut library = corrected(&computed, &[200, 200, 200]);
        // The rank asserts below are each row's position in the order: rank[row] = place, not the order of rows.
        let first: Vec<_> = (0..3).map(|row| library.buildup_key(row)).collect();
        assert!(first[0] < first[1] && first[1] < first[2]);
        assert_eq!(library.buildup_rank().unwrap(), [0, 1, 2]);

        // Track 1 (row 0) is set to a drop at 150 s of 200, 75 percent: it now sorts after row 1.
        library.set_drop_overrides(&HashMap::from([(1, DropOverride::At { tenths: 1500 })]));
        assert_eq!(library.effective_buildup(0), Buildup::Drop { percent: 75.0, before: 0.5 });
        assert_eq!(library.buildup_rank().unwrap(), [1, 0, 2]);
        assert_eq!(library.buildup().unwrap(), computed, "what the rule made of the tracks is untouched");

        // Track 2 (row 1) is set to no drop, with calm 0: the tracks without a drop come last, and the one
        // with the lowest calm (this one) is the very last, after track 3 (calm 0.3).
        library.set_drop_overrides(&HashMap::from([(2, DropOverride::NoDrop)]));
        assert_eq!(library.effective_buildup(1), Buildup::NoDrop { calm: 0.0 });
        assert!(library.buildup_key(1) > library.buildup_key(2));
        assert_eq!(library.buildup_rank().unwrap(), [0, 2, 1]);

        // Reset: the rule's outcomes and the first order are back.
        library.set_drop_overrides(&HashMap::new());
        assert_eq!((0..3).map(|row| library.buildup_key(row)).collect::<Vec<_>>(), first);
        assert_eq!(library.buildup_rank().unwrap(), [0, 1, 2]);
    }

    #[test]
    fn overrides_for_unknown_ids_are_dropped_and_a_track_without_length_keeps_its_outcome() {
        let computed = [Buildup::Drop { percent: 10.0, before: 0.5 }, Buildup::Drop { percent: 10.0, before: 0.5 }];
        let mut library = corrected(&computed, &[0, 200]);
        library.set_drop_overrides(&HashMap::from([(1, DropOverride::NoDrop), (2, DropOverride::NoDrop), (99, DropOverride::NoDrop)]));
        assert_eq!(library.effective_buildup(0), computed[0], "length 0: ignored");
        assert_eq!(library.effective_buildup(1), Buildup::NoDrop { calm: 0.0 });
        assert_eq!(library.drop_overrides.len(), 2, "id 99 is not in the library");
    }

    #[test]
    fn unchanged_overrides_keep_the_rank_and_changed_ones_rebuild_it() {
        let computed = [Buildup::Drop { percent: 10.0, before: 0.5 }, Buildup::Drop { percent: 50.0, before: 0.5 }];
        let mut library = corrected(&computed, &[200, 200]);
        let same = HashMap::from([(1, DropOverride::At { tenths: 1500 })]);
        library.set_drop_overrides(&same);
        assert_eq!(library.buildup_rank().unwrap(), [1, 0]);
        library.set_drop_overrides(&same);
        assert!(library.buildup_rank.get().is_some(), "same corrections: the rank stays built");
        library.set_drop_overrides(&HashMap::new());
        assert!(library.buildup_rank.get().is_none(), "changed corrections: the rank is rebuilt on the next sort");
        assert_eq!(library.buildup_rank().unwrap(), [0, 1]);
    }

    #[test]
    fn before_the_outcomes_are_read_an_override_changes_nothing() {
        let tracks = [crate::testing::TestTrack { id: 1, length_sec: 200, ..Default::default() }];
        let mut library = crate::testing::library_from(&tracks);
        library.set_drop_overrides(&HashMap::from([(1, DropOverride::NoDrop)]));
        assert_eq!(library.effective_buildup(0), Buildup::NotAnalysed);
        assert!(library.buildup_rank().is_none());
    }
}
