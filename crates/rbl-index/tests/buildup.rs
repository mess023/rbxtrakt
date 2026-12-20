//! Sorting by the Preview column: the length of each track's build-up,
//! handed in by the app and ordered in the index.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use rbl_index::folder::FolderEntry;
use rbl_index::testing::{library_from, TestTrack};
use rbl_index::{Buildup, Library, SortColumn, TrackSource, ViewSpec};

fn at(seconds: f64, before: f64) -> Buildup {
    Buildup::Drop { seconds, before }
}

fn calm(calm: f64) -> Buildup {
    Buildup::NoDrop { calm }
}

fn track(id: u64, length_sec: u32) -> TestTrack {
    TestTrack { id, title: "t", length_sec, ..TestTrack::default() }
}

/// A library of tracks `(seconds long, outcome)`, with ids from 1, whose
/// outcomes have been read.
fn library(tracks: &[(u32, Buildup)]) -> Library {
    let described: Vec<_> = (1..).zip(tracks).map(|(id, &(length_sec, _))| track(id, length_sec)).collect();
    let library = library_from(&described);
    library.buildup_or_read(|row| tracks[row as usize].1);
    library
}

fn spec(descending: bool) -> ViewSpec {
    ViewSpec {
        source: TrackSource::Collection,
        sort: SortColumn::Buildup,
        descending,
        query: String::new(),
        filter: Default::default(),
    }
}

fn ids(library: &Library, descending: bool) -> Vec<u64> {
    library.open_view(&spec(descending)).rows.iter().map(|&row| library.ids[row as usize]).collect()
}

#[test]
fn not_analysed_sorts_first_then_the_shortest_build_up_and_no_drop_last() {
    let library = library(&[
        (300, at(150.0, 0.3)),
        (300, calm(0.1)),
        (300, Buildup::NotAnalysed),
        (300, at(0.0, 0.0)),
        (300, at(25.0, 0.2)),
        (300, calm(0.05)),
        (300, Buildup::NotAnalysed),
    ]);
    assert_eq!(ids(&library, false), vec![3, 7, 4, 5, 1, 2, 6]);
    // Descending is the same order reversed: no drop first, the calmest
    // first, then the longest build-up, and not analysed last.
    assert_eq!(ids(&library, true), vec![6, 2, 1, 5, 4, 7, 3]);
    let mut rows = vec![0, 1, 2, 3, 4, 5, 6];
    library.sort_rows(&mut rows, SortColumn::Buildup, false);
    assert_eq!(rows, vec![2, 6, 3, 4, 0, 1, 5], "the link export's sort agrees");
}

#[test]
fn the_order_is_by_whole_seconds_of_build_up_then_the_thinnest_first() {
    let library = library(&[
        // 150 and 90 whole seconds, each twice, with a thicker and a
        // thinner build-up.
        (300, at(150.4, 0.5)),
        (300, at(89.6, 0.1)),
        (300, at(90.4, 0.3)),
        (300, at(149.6, 0.2)),
        // Half rounds to even: both are two seconds.
        (300, at(2.5, 0.9)),
        (300, at(2.4, 0.1)),
        // The same outcome twice: a tie, in row order when ascending.
        (300, at(2.4, 0.1)),
    ]);
    assert_eq!(ids(&library, false), vec![5, 6, 7, 3, 2, 1, 4]);
    // The header's first click: the longest build-up first and, among
    // equal seconds, the thinnest.
    assert_eq!(ids(&library, true), vec![4, 1, 2, 3, 7, 6, 5]);
}

#[test]
fn outcomes_that_were_never_read_keep_the_views_own_order() {
    let library = library_from(&[track(1, 300), track(2, 300), track(3, 300)]);
    assert!(library.buildup().is_none());
    assert_eq!(ids(&library, false), vec![1, 2, 3]);
    assert_eq!(ids(&library, true), vec![1, 2, 3]);
    assert!(library.buildup().is_none(), "a sort reads nothing by itself");
}

#[test]
fn the_outcomes_are_read_once_and_a_copy_of_the_library_keeps_them() {
    let library = library_from(&[track(1, 300), track(2, 300), track(3, 300)]);
    let reads = AtomicUsize::new(0);
    let read = |row: u32| {
        reads.fetch_add(1, Ordering::Relaxed);
        if row == 0 { calm(0.1) } else { at(f64::from(row), 0.5) }
    };
    let expected = [calm(0.1), at(1.0, 0.5), at(2.0, 0.5)];
    assert_eq!(library.buildup_or_read(read), expected);
    assert_eq!(library.buildup_or_read(|_| Buildup::NotAnalysed), expected, "what was read is kept");
    assert_eq!(reads.load(Ordering::Relaxed), 3);

    // A copy with other metadata, as an edit publishes one, sorts the same.
    let copy = library.clone();
    assert_eq!(copy.buildup(), Some(expected.as_slice()));
    assert_eq!(ids(&copy, true), vec![1, 3, 2]);
}

#[test]
fn a_large_library_reads_on_worker_threads_to_the_same_result() {
    let tracks: Vec<_> = (1..=5000).map(|id| track(id, 1200)).collect();
    let library = library_from(&tracks);
    // Three kinds in turn, so the parallel read has to keep each row's own
    // answer in its own place.
    let outcome = |row: u32| match row % 3 {
        0 => Buildup::NotAnalysed,
        1 => at(f64::from(row % 1200), 0.5),
        _ => calm(0.1),
    };
    let read = library.buildup_or_read(outcome);
    assert_eq!(read.len(), tracks.len());
    for (row, &got) in read.iter().enumerate() {
        assert_eq!(got, outcome(row as u32), "row {row}");
    }
    let view = library.open_view(&spec(false));
    let third = tracks.len().div_ceil(3);
    // Not analysed first, in row order; no drop last.
    assert!(view.rows[..third].iter().all(|&row| row % 3 == 0));
    assert!(view.rows[..third].windows(2).all(|pair| pair[0] < pair[1]));
    assert!(view.rows[third..2 * third].iter().all(|&row| row % 3 == 1));
    assert!(view.rows[2 * third..].iter().all(|&row| row % 3 == 2));
}

#[test]
fn a_folder_sorts_its_tracks_by_build_up_with_loose_files_among_the_not_analysed() {
    use FolderEntry::{File, Track};
    let tracks = [
        TestTrack { path: "/music/long.mp3", ..track(1, 300) },
        TestTrack { path: "/music/none.mp3", ..track(2, 300) },
        TestTrack { path: "/music/short.mp3", ..track(3, 300) },
    ];
    let listed = || -> Vec<(String, PathBuf)> {
        ["long.mp3", "loose.mp3", "none.mp3", "short.mp3"]
            .iter()
            .map(|name| ((*name).to_owned(), PathBuf::from(format!("/music/{name}"))))
            .collect()
    };

    let unread = library_from(&tracks);
    assert_eq!(
        unread.open_folder(listed(), &spec(false)).entries,
        [Track(0), File(0), Track(1), Track(2)],
        "the listing's order until the outcomes are read",
    );

    let library = library_from(&tracks);
    library.buildup_or_read(|row| [at(150.0, 0.3), calm(0.1), at(25.0, 0.2)][row as usize]);
    assert_eq!(library.open_folder(listed(), &spec(false)).entries, [File(0), Track(2), Track(0), Track(1)]);
    assert_eq!(library.open_folder(listed(), &spec(true)).entries, [Track(1), Track(0), Track(2), File(0)]);
}
