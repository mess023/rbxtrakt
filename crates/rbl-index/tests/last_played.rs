//! The Last played column: set after load, sorted in the index, never
//! played first.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use rbl_index::testing::{library_from, TestTrack};
use rbl_index::{Library, SortColumn, TrackSource, ViewSpec};

fn library(count: u64) -> Library {
    let tracks: Vec<_> = (1..=count).map(|id| TestTrack { id, title: "t", ..TestTrack::default() }).collect();
    library_from(&tracks)
}

fn ids(library: &Library, descending: bool) -> Vec<u64> {
    let view = library.open_view(&ViewSpec {
        source: TrackSource::Collection,
        sort: SortColumn::LastPlayed,
        descending,
        query: String::new(),
        filter: Default::default(),
    });
    view.rows.iter().map(|&row| library.ids[row as usize]).collect()
}

#[test]
fn never_played_sorts_first_then_oldest_to_newest() {
    let mut library = library(5);
    library.set_last_played(vec![3_000, 0, 1_000, 0, 2_000]);
    assert_eq!(ids(&library, false), vec![2, 4, 3, 5, 1]);
    // Descending is the same order reversed, never played last.
    assert_eq!(ids(&library, true), vec![1, 5, 3, 4, 2]);
    let mut rows = vec![0, 1, 2, 3, 4];
    library.sort_rows(&mut rows, SortColumn::LastPlayed, false);
    assert_eq!(rows, vec![1, 3, 2, 4, 0], "the link export's sort agrees");
}

#[test]
fn a_column_that_was_never_set_keeps_the_views_own_order() {
    let library = library(3);
    assert_eq!(ids(&library, false), vec![1, 2, 3]);
    assert_eq!(ids(&library, true), vec![1, 2, 3]);
}

#[test]
fn a_short_column_is_padded_with_never_played() {
    let mut library = library(3);
    library.set_last_played(vec![7]);
    assert_eq!(library.last_played, vec![7, 0, 0]);
    assert_eq!(ids(&library, false), vec![2, 3, 1]);
}

#[test]
fn a_new_play_moves_the_track_and_a_clone_keeps_the_order() {
    let mut library = library(3);
    library.set_last_played(vec![1_000, 2_000, 3_000]);
    let before = library.clone();
    let mut values = library.last_played.clone();
    values[0] = 4_000;
    library.set_last_played(values);
    assert_eq!(ids(&library, false), vec![2, 3, 1]);
    assert_eq!(ids(&before, false), vec![1, 2, 3], "an older snapshot keeps its own order");
}
