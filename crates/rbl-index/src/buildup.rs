//! How long a track builds up before its first drop.
//!
//! An RBXport-only order for the browser's Preview column, which rekordbox
//! does not sort by: the tracks with no drop at all and the longest build-ups
//! at one end, the tracks that start at full strength at the other.
//!
//! The drop is where the bass reaches full strength, so an intro with a
//! lighter kick counts as build-up. [`first_drop`] finds it in the bass band
//! of the 1,200-column three-band overview (`PWV6` in the `.2EX` analysis
//! file) and the track's length. It is a port of the reference definition the
//! heuristic was chosen with, in `f64` with the same operations in the same
//! order, so both give the same column for the same input.
//!
//! This crate does not read analysis files. The app reads each track's
//! overview and hands the outcome in ([`Library::buildup_or_read`]), once per
//! library snapshot and only when the browser sorts by the column.

use crate::{Library, Row};

/// The bass level is averaged over this many seconds.
const SMOOTH_S: f64 = 2.0;
/// A level must be held this long to count,
const HOLD_S: f64 = 8.0;
/// by at least this share of the columns in that stretch.
const KEEP: f64 = 0.8;
/// A track whose reference level is below this has no drop.
const FLOOR: f64 = 14.0;
/// The bass begins at this share of the reference level,
const START: f64 = 0.5;
/// and is at full strength at this share.
const FULL: f64 = 0.75;
/// The stretch before full strength must be below this share of the level
/// after it, or there was no build-up to speak of.
const STEP: f64 = 0.85;

/// How many columns `seconds` takes, at least 1, rounding half up.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "column counts stay far below 2^52, where an f64 is exact, and the cast saturates"
)]
fn columns_for(seconds: f64, count: usize, duration: f64) -> usize {
    ((seconds * count as f64 / duration + 0.5).floor() as usize).max(1)
}

/// The mean of `low` over a window of [`SMOOTH_S`] seconds around each
/// column: the columns `[i - w / 2, i - w / 2 + w)` that exist, for a window
/// of `w` columns.
#[allow(clippy::cast_precision_loss, reason = "sums and counts stay far below 2^52, where an f64 is exact")]
fn envelope(low: &[u8], duration: f64) -> Vec<f64> {
    let count = low.len();
    let window = columns_for(SMOOTH_S, count, duration);
    let mut prefix = Vec::with_capacity(count + 1);
    let mut sum = 0_u64;
    prefix.push(sum);
    for &level in low {
        sum += u64::from(level);
        prefix.push(sum);
    }
    let sum_to = |column: usize| prefix.get(column).copied().unwrap_or(0);
    (0..count)
        .map(|column| {
            let from = column.saturating_sub(window / 2);
            let to = column.saturating_add(window - window / 2).min(count);
            (sum_to(to) - sum_to(from)) as f64 / (to - from) as f64
        })
        .collect()
}

/// The first column at or above `level` where at least [`KEEP`] of the
/// `hold` columns from it are too. Columns past the end do not count.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "column counts stay far below 2^52, where an f64 is exact, and the cast saturates"
)]
fn first_hold(levels: &[f64], level: f64, hold: usize) -> Option<usize> {
    let count = levels.len();
    let need = (KEEP * hold as f64 - 1e-9).ceil() as usize;
    let mut prefix = Vec::with_capacity(count + 1);
    let mut above = 0_usize;
    prefix.push(above);
    for &value in levels {
        above += usize::from(value >= level);
        prefix.push(above);
    }
    let above_to = |column: usize| prefix.get(column).copied().unwrap_or(0);
    (0..count).find(|&column| {
        levels.get(column).is_some_and(|&value| value >= level)
            && above_to(column.saturating_add(hold).min(count)) - above_to(column) >= need
    })
}

/// The middle value, the upper of the two for an even count.
fn upper_median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
}

/// The column where a track's first drop is, or `None` when it has none.
///
/// `low` is the bass byte of each column of the track's overview and
/// `duration` its length in seconds. The build-up is `column * duration /
/// low.len()` seconds long.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "column counts stay far below 2^52, where an f64 is exact, and the rank is never negative"
)]
pub fn first_drop(low: &[u8], duration: f64) -> Option<usize> {
    let count = low.len();
    if count == 0 || duration <= 0.0 {
        return None;
    }
    let levels = envelope(low, duration);
    let hold = columns_for(HOLD_S, count, duration);
    // Nearest-rank 90th percentile.
    let mut sorted = levels.clone();
    sorted.sort_unstable_by(f64::total_cmp);
    let rank = (0.9 * count as f64).ceil() as usize;
    let reference = sorted.get(rank.saturating_sub(1)).copied()?;
    if reference < FLOOR {
        return None;
    }
    let begin = first_hold(&levels, START * reference, hold)?;
    let Some(top) = first_hold(&levels, FULL * reference, hold).filter(|&top| top > begin) else {
        return Some(begin);
    };
    let before = upper_median(levels.get(begin..top).unwrap_or_default());
    let after = upper_median(levels.get(top..top.saturating_add(hold).min(count)).unwrap_or_default());
    Some(if before < STEP * after { top } else { begin })
}

/// What the heuristic made of one track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Buildup {
    /// No usable overview: no analysis, no `.2EX`, no `PWV6` or an empty one.
    #[default]
    NotAnalysed,
    /// The first drop is at `column` of the overview's `columns`, and
    /// `column` is less than `columns`.
    Drop { column: u32, columns: u32 },
    /// An overview without a drop.
    NoDrop,
}

impl Buildup {
    /// The outcome for an overview's bass bytes and the track's length in
    /// seconds. An overview of a track with no length has no drop.
    #[must_use]
    pub fn of(low: &[u8], duration_sec: u32) -> Self {
        let Some(columns) = u32::try_from(low.len()).ok().filter(|&columns| columns > 0) else {
            return Self::NotAnalysed;
        };
        match first_drop(low, f64::from(duration_sec)).and_then(|column| u32::try_from(column).ok()) {
            Some(column) => Self::Drop { column, columns },
            None => Self::NoDrop,
        }
    }

    /// Where the drop is as a fraction of the track, in `[0, 1)`, when there
    /// is one.
    #[must_use]
    pub fn drop_at(self) -> Option<f64> {
        match self {
            Self::Drop { column, columns } if column < columns => Some(f64::from(column) / f64::from(columns)),
            _ => None,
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

    /// A row's place under the Preview column, ascending: not analysed, then
    /// by the seconds of build-up, then no drop. Not analysed for every row
    /// until the outcomes are read.
    pub(crate) fn buildup_key(&self, row: Row) -> (u8, u64) {
        let index = row as usize;
        match self.buildup().and_then(|all| all.get(index)).copied().unwrap_or_default() {
            Buildup::NotAnalysed => (0, 0),
            Buildup::Drop { column, columns } => {
                let duration = f64::from(self.length_sec.get(index).copied().unwrap_or(0));
                // Never negative, so the bits order as the numbers do.
                (1, (f64::from(column) * duration / f64::from(columns)).to_bits())
            }
            Buildup::NoDrop => (2, 0),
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

    /// A synthetic overview: its name, the track's length in seconds, runs
    /// of `(columns, bass level)` adding up to 1,200 columns, and the column
    /// the drop is expected at.
    type Case = (&'static str, f64, &'static [(usize, u8)], Option<usize>);

    /// The reference definition's cases, unchanged.
    const CASES: [Case; 12] = [
        ("full strength from the first column", 360.0, &[(1200, 40)], Some(0)),
        ("silence", 360.0, &[(1200, 0)], None),
        ("bass too quiet to be a drop", 360.0, &[(1200, 10)], None),
        ("lighter intro kick, then full strength", 360.0, &[(200, 24), (1000, 40)], Some(199)),
        ("intro almost at full strength: no build-up", 360.0, &[(200, 36), (1000, 40)], Some(0)),
        ("no bass for a minute, then the drop", 360.0, &[(200, 2), (1000, 40)], Some(202)),
        ("three minutes of build-up", 360.0, &[(600, 5), (600, 40)], Some(601)),
        ("leading silence, then full strength", 360.0, &[(50, 0), (1150, 40)], Some(52)),
        ("a four-second burst is not a drop", 360.0, &[(100, 3), (13, 40), (187, 3), (900, 40)], Some(302)),
        ("bass only in the last five seconds", 360.0, &[(1183, 0), (17, 40)], None),
        ("short file, one column per 25 ms", 30.0, &[(400, 4), (800, 40)], Some(418)),
        ("long mix, hold shorter than a column pair", 3600.0, &[(100, 4), (1100, 40)], Some(100)),
    ];

    fn expand(segments: &[(usize, u8)]) -> Vec<u8> {
        let low: Vec<u8> = segments.iter().flat_map(|&(count, level)| std::iter::repeat_n(level, count)).collect();
        assert_eq!(low.len(), 1200);
        low
    }

    #[test]
    fn the_twelve_reference_cases_hold() {
        for (name, duration, segments, expected) in CASES {
            assert_eq!(first_drop(&expand(segments), duration), expected, "{name}");
        }
    }

    #[test]
    fn an_overview_that_is_empty_or_of_a_track_without_a_length_has_no_column() {
        assert_eq!(first_drop(&[], 360.0), None);
        assert_eq!(first_drop(&[40; 1200], 0.0), None);
        assert_eq!(first_drop(&[40; 1200], -1.0), None);
        // A length so short that no level can be held for eight seconds of
        // columns: no drop, and no overflow on the way.
        assert_eq!(first_drop(&[40; 1200], 1e-300), None);
        assert_eq!(first_drop(&[40], 360.0), Some(0));
    }

    #[test]
    fn an_outcome_names_the_drop_as_a_fraction_of_the_track() {
        assert_eq!(Buildup::of(&[], 360), Buildup::NotAnalysed);
        assert_eq!(Buildup::of(&[40; 1200], 0), Buildup::NoDrop, "a usable overview of a track with no length");
        assert_eq!(Buildup::of(&[0; 1200], 360), Buildup::NoDrop);
        let drop = Buildup::of(&expand(&[(600, 5), (600, 40)]), 360);
        assert_eq!(drop, Buildup::Drop { column: 601, columns: 1200 });
        assert_eq!(drop.drop_at(), Some(601.0 / 1200.0));
        assert_eq!(Buildup::NoDrop.drop_at(), None);
        assert_eq!(Buildup::NotAnalysed.drop_at(), None);
        // An outcome that breaks its own rule draws no line.
        assert_eq!(Buildup::Drop { column: 5, columns: 5 }.drop_at(), None);
    }
}
