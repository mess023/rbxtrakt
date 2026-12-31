//! rekordbox's Related Tracks: the tracks that go with the one on the
//! player, under one of the section's criteria.
//!
//! Each criterion is a pass over the library's columns — a handful of
//! integer compares a row, the same cost as the filter bar — so the section
//! opens as fast as a playlist does. The track itself is left out: it is
//! related to nothing but itself.

use std::cmp::Reverse;
use std::collections::hash_map::RandomState;
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;

use crate::key::camelot_rank;
use crate::smart::Date;
use crate::view::RelatedCriterion;
use crate::{Library, Row, NO_ID};

/// How far either side of the track's BPM `BPM + KEY` reaches, in percent.
/// [OBS] rekordbox's `BPM + KEY` preset stores `"BPM": {"Type": 1, "Diff":
/// {"Diff": 5, "HaDo": 1}}` (see `rbl_db::new_library`): five percent
/// either side of the track's own BPM, double and half tempo included.
const BPM_DIFF_PERCENT: u32 = 5;
/// [OBS] `HaDo` in the same preset: also match around half and double the
/// track's BPM.
const BPM_HALF_DOUBLE: bool = true;
/// How many days `Same genre in 30 days` looks back.
const RECENT_DAYS: i64 = 30;

/// The BPM window, in hundredths of a BPM and inclusive at both ends, that
/// rekordbox 7 builds `diff` percent either side of `centre_x100`.
///
/// [OBS] `db::RelatedTrackCriteria::BPM::createFilterCondition` (rekordbox
/// 7, arm64): the ends are `centre * (1 - diff * 0.01)` and `centre * (1 +
/// diff * 0.01)` worked in doubles, floored at zero and rounded to the
/// nearest integer, ties to even; the filter keeps a track whose BPM lies in
/// `[low, high]` (filter operation 6 compares `low <= bpm && bpm <= high`).
fn bpm_window(centre_x100: u32, diff: u32) -> (u32, u32) {
    let pct = f64::from(diff) * 0.01;
    let centre = f64::from(centre_x100);
    (round_even(centre * (1.0 - pct)), round_even(centre * (pct + 1.0)))
}

/// `x` floored at zero and rounded to the nearest whole number, ties to
/// even, as rekordbox rounds its BPM windows; past `u32::MAX` it is
/// `u32::MAX`.
fn round_even(x: f64) -> u32 {
    let whole = x.max(0.0).round_ties_even().min(f64::from(u32::MAX));
    // Whole, non-negative and at most u32::MAX: the conversion is exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let whole = whole as u32;
    whole
}

/// Whether `theirs_x100` is within `diff` percent of `centre_x100`, or, with
/// `half_double`, of half or double it — rekordbox's BPM criterion in its
/// "within N% of the track's BPM" mode.
///
/// [OBS] The same function: with `HaDo` set it adds two more windows, one
/// round half the BPM (`centre * 0.5`, rounded ties to even, as an integer)
/// and one round double it (`centre * 2`); the windows are OR-ed (the
/// condition's all-must-match flag is clear). A track with no BPM (`0`)
/// matches nothing, as `0` lies in no window round a positive centre.
fn bpm_matches(centre_x100: u32, theirs_x100: u32, diff: u32, half_double: bool) -> bool {
    let within = |centre: u32| {
        let (low, high) = bpm_window(centre, diff);
        (low..=high).contains(&theirs_x100)
    };
    if within(centre_x100) {
        return true;
    }
    if !half_double {
        return false;
    }
    within(round_even(f64::from(centre_x100) * 0.5)) || within(centre_x100.saturating_mul(2))
}

/// Whether two wheel positions are the same key, its relative, or the key
/// either side of it: `1A` goes with `1A`, `1B`, `12A` and `2A`.
///
/// [OBS] This is rekordbox 7's `Related key 2` (`"Key": {"Typ2": 2}`, the
/// `BPM + KEY` preset's setting): `db::RelatedTrackKeySearch::Algorithm`
/// keeps a track whose key is the track's own, the same wheel number with
/// the other letter, or the same letter one number either way (12 wraps to
/// 1). `MusicKey` numbers keys round the Camelot wheel (its name table pairs
/// `1A` with `Abm`, `8A` with `Am`, …). The same rule backs the Traffic
/// Light help text: "Related Key 2: 2A/2B/1A/3A".
fn keys_go_together(a: u32, b: u32) -> bool {
    if a == u32::MAX || b == u32::MAX {
        return false;
    }
    if a == b || a ^ 1 == b {
        return true;
    }
    // Same letter, one step round the wheel of twelve either way.
    (a & 1) == (b & 1) && ((a + 2) % 24 == b || (b + 2) % 24 == a)
}

/// Whether a track in `to` can be mixed after one in `from`, for the queue's
/// "Keep this flow going". Both are wheel positions. Seen from `8A` (Am) those
/// are: the same key; one step either way (`7A`, `9A`); two steps up (`10A`),
/// the energy boost; the relative key (`8B`) and its neighbours (`7B`, `9B`);
/// and the major or minor on the same root (`11B`, A major).
///
/// Wider than [`keys_go_together`], which is rekordbox's own rule. After a
/// track without a key anything goes; a track without a key follows no key.
fn keys_mix(from: u32, to: u32) -> bool {
    if from == u32::MAX {
        return true;
    }
    if to == u32::MAX {
        return false;
    }
    let up = (to / 2 + 12 - from / 2) % 12;
    match (from & 1, to & 1) {
        (0, 1) => matches!(up, 0 | 1 | 3 | 11),
        (1, 0) => matches!(up, 0 | 1 | 9 | 11),
        _ => matches!(up, 0 | 1 | 2 | 11),
    }
}

/// Extends `chain`, whose last track is in the key `from`, to `count` tracks
/// of `found`, trying them in order and stepping back from a dead end. The
/// longest chain met is left in `best`; true once it is `count` long.
fn extend_chain(from: u32, found: &[(u32, Row)], count: usize, chain: &mut Vec<Row>, best: &mut Vec<Row>) -> bool {
    if chain.len() > best.len() {
        best.clone_from(chain);
    }
    if chain.len() >= count {
        return true;
    }
    for &(key, row) in found {
        if chain.contains(&row) || !keys_mix(from, key) {
            continue;
        }
        chain.push(row);
        if extend_chain(key, found, count, chain, best) {
            return true;
        }
        chain.pop();
    }
    false
}

impl Library {
    /// The rows related to `track` under `criterion`, in collection order.
    /// A track past the end of the library relates to nothing.
    #[must_use]
    pub fn related_rows(&self, track: Row, criterion: RelatedCriterion) -> Vec<Row> {
        let at = track as usize;
        if at >= self.len() {
            return Vec::new();
        }
        let rows = 0..u32::try_from(self.len()).unwrap_or(u32::MAX);
        match criterion {
            RelatedCriterion::BpmAndKey => {
                let bpm = self.bpm_x100.get(at).copied().unwrap_or(0);
                // The preset's key setting also has `"Typ1": 1`, which makes
                // rekordbox take the key from the search's extra deck
                // information rather than the track's tag [OBS]; that this is
                // the deck's key-shifted "Current key" is [UNKNOWN] (the UI
                // offers "Track's key" and "Current key"). This uses the
                // track's key, which is the same with no key shift.
                let key = self.key.get(at).map_or(u32::MAX, |&id| camelot_rank(self.keys.name(id)));
                // A track with no BPM or no key is matched on what it has:
                // [OBS] rekordbox's BPM search returns without narrowing when
                // the track's BPM is 0, and its key search does the same
                // when the track's key is not one of the 24. With neither
                // there is nothing to relate it by [ASSUME].
                if bpm == 0 && key == u32::MAX {
                    return Vec::new();
                }
                rows.filter(|&r| {
                    if r == track {
                        return false;
                    }
                    let other = usize::try_from(r).unwrap_or(usize::MAX);
                    if bpm != 0 {
                        let theirs = self.bpm_x100.get(other).copied().unwrap_or(0);
                        if !bpm_matches(bpm, theirs, BPM_DIFF_PERCENT, BPM_HALF_DOUBLE) {
                            return false;
                        }
                    }
                    if key != u32::MAX {
                        let theirs = self.key.get(other).map_or(u32::MAX, |&id| camelot_rank(self.keys.name(id)));
                        if !keys_go_together(key, theirs) {
                            return false;
                        }
                    }
                    true
                })
                .collect()
            }
            RelatedCriterion::SameGenreRecent => {
                let genre = self.genre.get(at).copied().unwrap_or(0);
                if genre == 0 {
                    return Vec::new();
                }
                let since = Date::today().days_ago(RECENT_DAYS).days();
                rows.filter(|&r| {
                    if r == track {
                        return false;
                    }
                    let other = usize::try_from(r).unwrap_or(usize::MAX);
                    self.genre.get(other).copied() == Some(genre)
                        && Date::parse(self.date_added.get(other)).is_some_and(|added| added.days() >= since)
                })
                .collect()
            }
            RelatedCriterion::SameArtist => {
                let artist = self.artist.get(at).copied().unwrap_or(0);
                if artist == 0 {
                    return Vec::new();
                }
                rows.filter(|&r| r != track && self.artist.get(usize::try_from(r).unwrap_or(usize::MAX)).copied() == Some(artist))
                    .collect()
            }
            RelatedCriterion::Suggestion => {
                let followed = self.followed_in_history(track);
                if followed.is_empty() {
                    return self.related_rows(track, RelatedCriterion::BpmAndKey);
                }
                followed
            }
        }
    }

    /// The rows that go on from `seeds`, for the queue's "Keep this flow
    /// going": in a genre one of the seeds has and within
    /// [`BPM_DIFF_PERCENT`] of the seeds' average BPM. A genre or a BPM no
    /// seed has is not asked for.
    ///
    /// A shared My Tag is a preference, as most collections are tagged in
    /// part: the rows sharing the most tags come first, those sharing none
    /// last. Only seeds with neither a genre nor a BPM ask for a shared tag.
    /// Among equals the order is random, so the same seeds do not always lead
    /// to the same tracks. The seeds and `exclude` are left out.
    #[must_use]
    pub fn flow_rows(&self, seeds: &[Row], exclude: &[Row]) -> Vec<Row> {
        // By folded name: two genre records may carry the same name.
        let genre_of = |row: Row| self.genres.folded(self.genre.get(row as usize).copied().unwrap_or(NO_ID));
        let bpm_of = |row: Row| self.bpm_x100.get(row as usize).copied().unwrap_or(0);
        let genres: HashSet<&str> = seeds.iter().map(|&row| genre_of(row)).filter(|name| !name.is_empty()).collect();
        let tags: HashSet<i32> = seeds.iter().flat_map(|&row| self.my_tag_keys(row as usize)).copied().collect();
        let (sum, count) = seeds
            .iter()
            .map(|&row| u64::from(bpm_of(row)))
            .filter(|&bpm| bpm > 0)
            .fold((0_u64, 0_u64), |(sum, count), bpm| (sum + bpm, count + 1));
        let average = u32::try_from(sum.checked_div(count).unwrap_or(0)).unwrap_or(0);
        // Nothing but tags to go by. Without tags either, nothing fits.
        let tags_only = genres.is_empty() && average == 0;
        let left_out: HashSet<Row> = seeds.iter().chain(exclude).copied().collect();
        let random = RandomState::new();
        let mut fits: Vec<(Reverse<usize>, u64, Row)> = (0..u32::try_from(self.len()).unwrap_or(u32::MAX))
            .filter(|&row| genres.is_empty() || genres.contains(genre_of(row)))
            .filter(|&row| average == 0 || bpm_matches(average, bpm_of(row), BPM_DIFF_PERCENT, false))
            .filter(|row| !left_out.contains(row))
            .filter_map(|row| {
                let shared = self.my_tag_keys(row as usize).iter().filter(|&tag| tags.contains(tag)).count();
                (!tags_only || shared > 0).then(|| (Reverse(shared), random.hash_one(row), row))
            })
            .collect();
        fits.sort_unstable();
        fits.into_iter().map(|(_, _, row)| row).collect()
    }

    /// At most `count` of the `ranked` rows, in an order in which each one's
    /// key mixes with the key of the row before it (see [`keys_mix`]); the
    /// first follows `last`. A higher ranked row goes first where the keys
    /// leave a choice. With no chain of `count` rows it is the longest there
    /// is. A row that `usable` refuses is left out.
    ///
    /// The search steps back from dead ends, so `count` has to stay small.
    #[must_use]
    pub fn flow_chain(&self, last: Option<Row>, ranked: &[Row], count: usize, usable: impl Fn(Row) -> bool) -> Vec<Row> {
        let key_of = |row: Row| self.key.get(row as usize).map_or(u32::MAX, |&id| camelot_rank(self.keys.name(id)));
        // No chain needs more than `count` rows of one key.
        let mut taken: HashMap<u32, usize> = HashMap::new();
        let mut found: Vec<(u32, Row)> = Vec::new();
        for &row in ranked {
            let key = key_of(row);
            let of_key = taken.entry(key).or_insert(0);
            if *of_key < count && usable(row) {
                *of_key += 1;
                found.push((key, row));
            }
        }
        // Rows without a key only where nothing else is left. The sort is
        // stable, so the ranking stands.
        found.sort_by_key(|&(key, _)| key == u32::MAX);
        let mut best = Vec::new();
        extend_chain(last.map_or(u32::MAX, key_of), &found, count, &mut Vec::new(), &mut best);
        best
    }

    /// The tracks that came right after `track` in the history sessions,
    /// the most often first and, among equals, the one played that way
    /// most recently first. Sessions are in the histories' order, which is
    /// by date, so a later session is a later play.
    fn followed_in_history(&self, track: Row) -> Vec<Row> {
        let histories = self.histories();
        let mut count: HashMap<Row, (u32, usize)> = HashMap::new();
        for (session, members) in histories.members.iter().enumerate() {
            for pair in members.windows(2) {
                if pair[0] == track && pair[1] != track {
                    let entry = count.entry(pair[1]).or_insert((0, 0));
                    entry.0 += 1;
                    entry.1 = session;
                }
            }
        }
        let mut ranked: Vec<(Row, (u32, usize))> = count.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        ranked.into_iter().map(|(row, _)| row).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_goes_with_itself_its_relative_and_its_neighbours() {
        let a1 = camelot_rank("Abm");
        let b1 = camelot_rank("B");
        let a2 = camelot_rank("Ebm");
        let a12 = camelot_rank("Dbm");
        let a3 = camelot_rank("Bbm");
        assert!(keys_go_together(a1, a1));
        assert!(keys_go_together(a1, b1));
        assert!(keys_go_together(a1, a2));
        assert!(keys_go_together(a1, a12));
        assert!(!keys_go_together(a1, a3));
        assert!(!keys_go_together(a1, camelot_rank("F#")));
        assert!(!keys_go_together(u32::MAX, a1));
    }

    #[test]
    fn the_bpm_window_is_five_percent_either_side_rounded_ties_to_even() {
        assert_eq!(bpm_window(12800, 5), (12160, 13440));
        // 12810 × 0.95 = 12169.5 and × 1.05 = 13450.5: both ties go even.
        assert_eq!(bpm_window(12810, 5), (12170, 13450));
        assert_eq!(bpm_window(12800, 0), (12800, 12800));
        assert_eq!(bpm_window(0, 5), (0, 0));
    }

    #[test]
    fn a_bpm_matches_inside_the_window_at_its_own_half_or_double_tempo() {
        // Both ends are in.
        assert!(bpm_matches(12800, 12160, 5, true));
        assert!(bpm_matches(12800, 13440, 5, true));
        assert!(!bpm_matches(12800, 12159, 5, true));
        assert!(!bpm_matches(12800, 13441, 5, true));
        // Half 170 is 85, ±5% is 80.75 to 89.25; double is 340, 323 to 357.
        assert!(bpm_matches(17000, 8500, 5, true));
        assert!(bpm_matches(17000, 8075, 5, true));
        assert!(!bpm_matches(17000, 8074, 5, true));
        assert!(bpm_matches(17000, 34000, 5, true));
        assert!(bpm_matches(17000, 35700, 5, true));
        assert!(!bpm_matches(17000, 35701, 5, true));
        // Without half/double only the track's own tempo counts.
        assert!(!bpm_matches(17000, 8500, 5, false));
        assert!(!bpm_matches(17000, 34000, 5, false));
        // Half of an odd hundredth rounds ties to even: 12801 / 2 is 6400.
        assert!(bpm_matches(12801, 6080, 5, true));
        // No BPM is in no window.
        assert!(!bpm_matches(12800, 0, 5, true));
    }

    #[test]
    fn bpm_and_key_takes_half_and_double_tempo_tracks_in_a_related_key() {
        use crate::testing::{library_from, TestTrack};
        let track = |id: u64, bpm: u32, key: &'static str| TestTrack { id, title: "t", artist: "a", bpm_x100: bpm, key, ..TestTrack::default() };
        let lib = library_from(&[
            track(1, 17400, "Am"), // the track: 174, 8A
            track(2, 8700, "Am"),  // half tempo, same key
            track(3, 34800, "C"),  // double tempo, 8B
            track(4, 17400, "Em"), // same tempo, 9A
            track(5, 8700, "F#"),  // half tempo, 2B: not a related key
            track(6, 12800, "Am"), // same key, 128 is no tempo of 174's
            track(7, 18270, "Dm"), // 182.7 is the top of the window, 7A
            track(8, 18271, "Am"), // just past it
        ]);
        assert_eq!(lib.related_rows(0, RelatedCriterion::BpmAndKey), vec![1, 2, 3, 6]);
    }

    #[test]
    fn the_flow_goes_on_in_the_genre_and_the_average_bpm_with_shared_tags_first() {
        use crate::testing::{library_from, set_track_my_tags, TestTrack};
        let track = |id: u64, genre: &'static str, bpm_x100: u32| TestTrack { id, bpm_x100, genre, ..TestTrack::default() };
        let tracks = [
            track(1, "House", 12800), // the seeds: 126 BPM on average
            track(2, "house", 12400),
            track(3, "House", 12600),
            track(4, "House", 12600),
            track(5, "Techno", 12600), // another genre
            track(6, "House", 13300),  // past 5% of 126
            track(7, "House", 12600),  // no tag: fits, but comes last
            track(8, "House", 12600),  // already in the queue
            track(9, "House", 0),      // no BPM
        ];
        let sorted = |mut rows: Vec<Row>| {
            rows.sort_unstable();
            rows
        };
        let mut lib = library_from(&tracks);
        // Nobody tagged anything: genre and BPM decide.
        assert_eq!(sorted(lib.flow_rows(&[0, 1], &[7])), vec![2, 3, 6]);
        // Row 3 shares both tags of the seeds, row 2 one of them.
        set_track_my_tags(&mut lib, vec![(0, 7), (1, 9), (2, 7), (3, 7), (3, 9), (4, 7), (5, 7), (7, 7), (8, 7)]);
        assert_eq!(lib.flow_rows(&[0, 1], &[7]), vec![3, 2, 6]);
        // A seed without genre or BPM of its own asks for its tag alone.
        let mut bare = library_from(&[track(1, "", 0), track(2, "Techno", 9000), track(3, "House", 12600)]);
        set_track_my_tags(&mut bare, vec![(0, 7), (1, 7)]);
        assert_eq!(bare.flow_rows(&[0], &[]), vec![1]);
        assert_eq!(bare.flow_rows(&[], &[]).first(), None);
    }

    #[test]
    fn a_key_mixes_into_its_neighbours_its_relatives_and_the_same_root() {
        // Every wheel position a track may go on to, by its Camelot code.
        let after = |from: &str| -> Vec<String> {
            let mut codes = Vec::new();
            for number in 1..=12 {
                for letter in ['A', 'B'] {
                    let code = format!("{number}{letter}");
                    if keys_mix(camelot_rank(from), camelot_rank(&code)) {
                        codes.push(code);
                    }
                }
            }
            codes
        };
        assert_eq!(after("8A"), ["7A", "7B", "8A", "8B", "9A", "9B", "10A", "11B"]);
        assert_eq!(after("8B"), ["5A", "7A", "7B", "8A", "8B", "9A", "9B", "10B"]);
        // Round the wheel, past 12 and below 1.
        assert_eq!(after("12A"), ["1A", "1B", "2A", "3B", "11A", "11B", "12A", "12B"]);
        assert_eq!(after("1B"), ["1A", "1B", "2A", "2B", "3B", "10A", "12A", "12B"]);
        assert!(keys_mix(u32::MAX, camelot_rank("8A")));
        assert!(!keys_mix(camelot_rank("8A"), u32::MAX));
    }

    #[test]
    fn a_flow_chain_mixes_each_key_into_the_next_from_the_last_track_on() {
        use crate::testing::{library_from, TestTrack};
        let track = |id: u64, key: &'static str| TestTrack { id, key, ..TestTrack::default() };
        let lib = library_from(&[
            track(1, "8A"), // the last of the queue
            track(2, "2B"),
            track(3, "10A"),
            track(4, "9A"),
            track(5, ""),
            track(6, "3B"),
        ]);
        let any = |_: Row| true;
        // 2B and 3B are out of reach, so 10A comes first; then 9A, a step back.
        assert_eq!(lib.flow_chain(Some(0), &[1, 2, 3, 4, 5], 2, any), vec![2, 3]);
        // No third one: the longest chain there is.
        assert_eq!(lib.flow_chain(Some(0), &[1, 2, 3, 4, 5], 3, any), vec![2, 3]);
        // A file that is gone.
        assert_eq!(lib.flow_chain(Some(0), &[1, 2, 3, 4, 5], 2, |row| row != 2), vec![3]);
        // After a track without a key anything goes, one with a key first.
        assert_eq!(lib.flow_chain(Some(4), &[4, 3, 2], 2, any), vec![3, 2]);
        assert_eq!(lib.flow_chain(None, &[4], 1, any), vec![4]);

        // 7A is ranked first and mixes after 8A, but nothing goes on from it.
        let lib = library_from(&[track(1, "8A"), track(2, "7A"), track(3, "10A"), track(4, "12A"), track(5, "1A")]);
        assert_eq!(lib.flow_chain(Some(0), &[1, 2, 3, 4], 3, any), vec![2, 3, 4]);
    }

    #[test]
    fn a_suggestion_is_what_followed_the_track_in_past_sets_or_its_bpm_and_key_matches() {
        use crate::testing::{add_history, library_from, TestTrack};
        let track = |id: u64, bpm: u32, key: &'static str| TestTrack { id, title: "t", artist: "a", bpm_x100: bpm, key, ..TestTrack::default() };
        let mut lib = library_from(&[
            track(1, 12800, "Am"),
            track(2, 12800, "Am"),
            track(3, 12800, "Em"),
            track(4, 17000, "C"),
            track(5, 12800, "Am"),
        ]);
        // Three sets: 0 was followed by 3 twice and by 1 once, the latest
        // set having 3 after it; 4 was never followed.
        add_history(&mut lib, "one", &[0, 3, 4]);
        add_history(&mut lib, "two", &[2, 0, 1]);
        add_history(&mut lib, "three", &[0, 3]);
        assert_eq!(lib.related_rows(0, RelatedCriterion::Suggestion), vec![3, 1]);
        // Never played after anything: what goes with it by BPM and key.
        let fallback = lib.related_rows(1, RelatedCriterion::Suggestion);
        assert_eq!(fallback, lib.related_rows(1, RelatedCriterion::BpmAndKey));
        // Rows, not ids: the 170 BPM track is row 3.
        assert_eq!(fallback, vec![0, 2, 4]);
    }
}
