//! The rows and the sort the Queue panel asks for, over a fixture library.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::indexing_slicing)]

use rbl_db::fixture::track_id;
use tauri::async_runtime::block_on;
use tauri::Manager;

use super::*;

/// A track in the queue that is no track of the library.
const LOOSE: &str = "file:/music/loose.mp3";

/// An app over a fixture library of six tracks, whose BPM climbs.
fn app() -> (tempfile::TempDir, tauri::App<tauri::test::MockRuntime>) {
    let dir = tempfile::tempdir().unwrap();
    let location = rbl_db::fixture::build(dir.path(), rbl_db::fixture::Shape {
        tracks: 6, playlists: 0, history_sessions: 0, ..Default::default()
    }).unwrap();
    let state = AppState::with_backups(dir.path().join("backups"));
    let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
    state.set_library_from_db(rbl_index::load(&db).unwrap().0, false, 0, &db).unwrap();
    let app = tauri::test::mock_app();
    app.manage(Arc::new(state));
    (dir, app)
}

#[test]
fn each_queued_track_comes_back_as_it_is_now_in_the_order_asked_for() {
    let (_dir, app) = app();
    let asked = vec![track_id(4), LOOSE.to_owned(), track_id(1), "999999999".to_owned(), track_id(4)];
    let ids = |rows: &[Option<RowDto>]| rows.iter().map(|row| row.as_ref().map(|row| row.id.clone())).collect::<Vec<_>>();
    let expected = [Some(track_id(4)), None, Some(track_id(1)), None, Some(track_id(4))];

    let plain = block_on(track_rows(app.state(), asked.clone(), None)).unwrap();
    assert_eq!(ids(&plain), expected);
    assert!(plain.iter().flatten().all(|row| row.extra.is_none() && row.date_labels.is_empty()));

    block_on(set_track_rating(app.handle().clone(), app.state(), vec![track_id(1)], 4)).unwrap();
    let columns = vec!["size".to_owned(), "lastPlayed".to_owned(), "dateAdded".to_owned()];
    let rows = block_on(track_rows(app.state(), asked, Some(columns))).unwrap();
    assert_eq!(ids(&rows), expected);
    assert_eq!(rows[2].as_ref().unwrap().rating, 4, "the rating set after the first read");
    for row in rows.iter().flatten() {
        let extra = row.extra.as_ref().unwrap();
        assert!(extra.contains_key("size") && extra.contains_key("lastPlayed"));
        assert!(row.date_labels.contains_key("dateAdded"));
    }
}

#[test]
fn queued_tracks_sort_as_a_track_list_does_with_the_unknown_ones_last() {
    let (_dir, app) = app();
    let asked = vec![track_id(3), LOOSE.to_owned(), track_id(5), track_id(0), "999999999".to_owned(), track_id(3), LOOSE.to_owned()];
    let sort = |column: &str, descending| {
        block_on(sort_tracks(app.state(), asked.clone(), column.to_owned(), descending)).unwrap()
    };
    let with_others = |tracks: [usize; 3]| {
        tracks.into_iter().map(track_id).chain([LOOSE.to_owned(), "999999999".to_owned()]).collect::<Vec<_>>()
    };
    assert_eq!(sort("bpm", false), with_others([0, 3, 5]));
    assert_eq!(sort("bpm", true), with_others([5, 3, 0]));
    // The list's own order, not the collection's.
    assert_eq!(sort("trackNo", false), with_others([3, 5, 0]));
    assert_eq!(sort("trackNo", true), with_others([0, 5, 3]));
}

#[test]
fn more_tracks_than_the_queue_holds_are_refused() {
    let (_dir, app) = app();
    let full = vec![track_id(0); MAX_QUEUE_TRACKS];
    assert_eq!(block_on(track_rows(app.state(), full.clone(), None)).unwrap().len(), MAX_QUEUE_TRACKS);
    assert_eq!(block_on(sort_tracks(app.state(), full.clone(), "title".to_owned(), false)).unwrap(), [track_id(0)]);

    let over = [full, vec![track_id(1)]].concat();
    let rows = block_on(track_rows(app.state(), over.clone(), None));
    assert!(rows.is_err_and(|error| error.kind == ErrorKind::Malformed));
    let sorted = block_on(sort_tracks(app.state(), over, "title".to_owned(), false));
    assert!(sorted.is_err_and(|error| error.kind == ErrorKind::Malformed));
}
