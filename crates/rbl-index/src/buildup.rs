//! How long a track builds up before its first drop, as a share of its
//! overview's width.
//!
//! An RBXport-only order for the browser's Preview column, which rekordbox
//! does not sort by: the tracks with no drop at all and the longest build-ups
//! at one end, the tracks that start at full strength at the other.
//!
//! The drop is where the waveform turns thick and red: each column of the
//! 1,200-column colour overview (`PWV4` in the `.EXT` analysis file) is
//! weighed by its height times its share of red, and the drop is where that
//! level first holds at most of the track's loud level. [`Buildup::of`] is a
//! port of the reference definition the rule was chosen with, in `f64` with
//! the same operations in the same order, so both give the same drop for the
//! same input. Only `before` may differ in its last bits: it sums the heights
//! as integers, which only matters as a tie-break.
//!
//! This crate does not read analysis files. The app reads each track's
//! overview and hands the outcome in ([`Library::buildup_or_read`]), once per
//! library snapshot and only when the browser sorts by the column.

use crate::{Library, Row};

/// The level is averaged over this many seconds,
const SMOOTH_S: f64 = 4.0;
/// and must be held this long to count as the drop.
const HOLD_S: f64 = 4.0;
/// The track's loud level is this percentile of its averaged level.
const PCT: usize = 90;
/// The drop is where the level reaches this share of the loud level.
const DROP_SHARE: f64 = 0.80;
/// A track whose loud level is below this has no drop.
const NO_DROP: f64 = 0.20;
/// Bytes per column of a `PWV4` overview: height, two unused, red, green,
/// blue.
const STRIDE: usize = 6;

/// What the rule made of one track.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Buildup {
    /// No usable overview: no analysis, no `.EXT`, no `PWV4` or an empty
    /// one, or a track without a length.
    #[default]
    NotAnalysed,
    /// The first drop is `percent` of the way through the overview, in
    /// `[0, 100)`; `before` is the mean height, in `[0, 1]`, of the columns
    /// before it, 0 when there are none.
    Drop { percent: f64, before: f64 },
    /// No drop; `calm` is the track's loud level, lower for a calmer track.
    NoDrop { calm: f64 },
}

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

impl Buildup {
    /// The outcome for a `PWV4` overview and the track's length in seconds.
    /// An empty overview, or a track without a length, is not analysed.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "column counts and sums stay far below 2^52, where an f64 is exact, and the casts saturate"
    )]
    pub fn of(pwv4: &[u8], duration_sec: u32) -> Self {
        let seconds = f64::from(duration_sec);
        let columns: Vec<&[u8]> = pwv4.chunks_exact(STRIDE).collect();
        let count = columns.len();
        if count == 0 || seconds <= 0.0 {
            return Self::NotAnalysed;
        }
        let per_second = count as f64 / seconds;
        let height = |column: &[u8]| column.first().copied().unwrap_or(0);
        // Height times the share of red: thick and red is loud.
        let energy: Vec<f64> = columns
            .iter()
            .map(|&column| {
                let channel = |at: usize| column.get(at).map_or(0, |&byte| u16::from(byte));
                let (red, total) = (channel(3), channel(3) + channel(4) + channel(5));
                let share = if total == 0 { 0.0 } else { f64::from(red) / f64::from(total) };
                f64::from(height(column)) / 127.0 * share
            })
            .collect();

        // A centred moving mean over `window` columns: `[i - window / 2,
        // i - window / 2 + window)`, clipped at both ends and always divided
        // by `window`, as numpy's same-size convolution pads with zeros.
        let window = ((SMOOTH_S * per_second) as usize).max(1);
        let mut prefix = Vec::with_capacity(count + 1);
        let mut sum = 0.0;
        prefix.push(sum);
        for &value in &energy {
            sum += value;
            prefix.push(sum);
        }
        let sum_to = |column: usize| prefix.get(column).copied().unwrap_or(0.0);
        let levels: Vec<f64> = (0..count)
            .map(|column| {
                let from = column.saturating_sub(window / 2);
                let to = column.saturating_add(window - window / 2).min(count);
                (sum_to(to) - sum_to(from)) / window as f64
            })
            .collect();

        let reference = percentile(&levels, PCT);
        if reference < NO_DROP {
            return Self::NoDrop { calm: reference };
        }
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
        let before = if drop == 0 {
            0.0
        } else {
            let total_height: u64 = columns.iter().take(drop).map(|&column| u64::from(height(column))).sum();
            total_height as f64 / 127.0 / drop as f64
        };
        // The window and the hold stay in seconds; only the length that
        // sorts is a share of the overview, so short and long tracks compare
        // by how much of the waveform builds up.
        Self::Drop { percent: drop as f64 * 100.0 / count as f64, before }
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

    /// A row's place under the Preview column ([`Buildup::sort_key`]). Not
    /// analysed for every row until the outcomes are read.
    pub(crate) fn buildup_key(&self, row: Row) -> (u8, u64, u64) {
        self.buildup().and_then(|all| all.get(row as usize)).copied().unwrap_or_default().sort_key()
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
    /// seconds.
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
}
