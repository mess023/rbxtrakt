//! A library exported to Traktor NML and imported into a fresh library keeps
//! its tags, cues, loops and playlists.
//!
//! Both libraries are fixtures in tempdirs and the audio files are written
//! here; nothing can reach an installed library or a real Traktor collection.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::path::Path;

use rbl_core::nml::{NmlDocument, NmlStamp, PathStyle, TrackTiming};
use rbl_db::details::{track_details, TrackDetails};
use rbl_db::fixture::{self, Shape};
use rbl_db::nml::{import, NmlImportOptions};
use rbl_db::nml_source::cue_names;
use rbl_db::write::{TrackField, Writer, ROOT};
use rbl_db::{Library as Db, OpenMode};
use rbl_index::nml_export::{export_nml, NmlExportInput};

/// A fixture library with one track whose file does not exist, so it drops
/// out of the round trip. The writer comes first so it closes before its
/// folder goes.
fn library() -> (Writer, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let shape = Shape { tracks: 1, playlists: 0, tracks_per_playlist: 0, history_sessions: 0, start_usn: 1000 };
    let location = fixture::build(dir.path(), shape).expect("build the fixture");
    let writer = Writer::open(location, dir.path().join("backups")).expect("open for writing");
    (writer, dir)
}

/// A minimal but genuine WAV, so the tag reader has something real to open.
fn write_wav(path: &Path, seconds: u32) {
    let rate = 44_100_u32;
    let samples = rate * seconds;
    let data_len = samples * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1_u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.resize(44 + data_len as usize, 0);
    std::fs::write(path, out).unwrap();
}

fn style() -> PathStyle<'static> {
    PathStyle::native("Macintosh HD")
}

fn details(writer: &Writer, id: &str) -> TrackDetails {
    track_details(writer.library().connection(), id).unwrap().expect("details")
}

/// `(Kind, InMsec, OutMsec or -1, Comment)` of a track's live cues, by kind, start and end.
fn cues(writer: &Writer, id: &str) -> Vec<(i64, i64, i64, String)> {
    let mut stmt = writer
        .library()
        .connection()
        .prepare(
            "SELECT Kind, InMsec, COALESCE(OutMsec, -1), COALESCE(Comment, '') FROM djmdCue
             WHERE ContentID = ?1 AND rb_local_deleted = 0 ORDER BY Kind, InMsec, COALESCE(OutMsec, -1)",
        )
        .unwrap();
    stmt.query_map([id], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?))
    })
    .unwrap()
    .map(|r| r.unwrap())
    .collect()
}

/// The tracks of the live playlist with this name, in order.
fn members(writer: &Writer, name: &str) -> Vec<String> {
    let mut stmt = writer
        .library()
        .connection()
        .prepare(
            "SELECT s.ContentID FROM djmdSongPlaylist s JOIN djmdPlaylist p ON p.ID = s.PlaylistID
             WHERE p.Name = ?1 AND p.rb_local_deleted = 0 AND s.rb_local_deleted = 0 ORDER BY s.TrackNo",
        )
        .unwrap();
    stmt.query_map([name], |r| r.get::<_, String>(0)).unwrap().map(|r| r.unwrap()).collect()
}

#[test]
fn a_library_exported_to_traktor_nml_and_imported_again_keeps_its_tags_cues_and_playlists() {
    let audio = tempfile::tempdir().unwrap();
    let one = audio.path().join("One.wav");
    let two = audio.path().join("Two.wav");
    write_wav(&one, 2);
    write_wav(&two, 2);

    // The source: every tag the round trip carries, hot cues A, B (a loop)
    // and D, a memory cue and a named memory loop, and a playlist.
    let (mut source, _source_dir) = library();
    let a = source.import_file(&one).unwrap();
    let b = source.import_file(&two).unwrap();
    for (field, value) in [
        (TrackField::Title, "Round Trip"),
        (TrackField::Artist, "Test & Co"),
        (TrackField::Album, "Album"),
        (TrackField::TrackNumber, "5"),
        (TrackField::Genre, "House"),
        (TrackField::Label, "Label"),
        (TrackField::Remixer, "Remixer"),
        (TrackField::Composer, "Composer"),
        (TrackField::PlayCount, "7"),
        (TrackField::Year, "2019"),
    ] {
        source.set_field(&a, field, value).unwrap();
    }
    source.set_comment(&a, "a & b").unwrap();
    source.set_rating(&a, 3).unwrap();
    source.set_color(&a, Some("5")).unwrap();
    source.ensure_detected_key("Am").unwrap();
    source.set_field(&a, TrackField::Key, "Am").unwrap();
    source.set_bpm_x100(&a, 12_800).unwrap();
    let hot_a = source.add_cue(&a, 1, 1000).unwrap();
    source.set_cue_comment(&hot_a, "Drop").unwrap();
    source.add_loop(&a, 2, 2000, 3500, 0).unwrap();
    source.add_cue(&a, 5, 4000).unwrap();
    source.add_cue(&a, 0, 6000).unwrap();
    let memory_loop = source.add_loop(&a, 0, 7000, 7500, 0).unwrap();
    source.set_cue_comment(&memory_loop, "Break").unwrap();
    source.set_field(&b, TrackField::Title, "Second").unwrap();
    let list = source.create_playlist("Round trip", ROOT).unwrap();
    source.add_tracks(&list, &[b.clone(), a.clone()]).unwrap();

    // Out to NML text and back.
    let db = Db::open(source.library().location().clone(), OpenMode::ReadOnly).unwrap();
    let (index, _stats) = rbl_index::load(&db).unwrap();
    let names = cue_names(db.connection()).unwrap();
    let keys = HashMap::new();
    let volume_ids = HashMap::new();
    let stamp = NmlStamp { date: "2026/12/13".to_owned(), time: 4000, iso: "2026-12-13T01:06:40".to_owned() };
    let input = NmlExportInput {
        style: style(),
        stamp: &stamp,
        keys: &keys,
        cue_names: &names,
        volume_ids: &volume_ids,
        lock_grids: false,
    };
    let (exported, _export_report) = export_nml(&index, &input, &|_: rbl_index::Row| TrackTiming::default());
    let document = NmlDocument::parse(&exported.to_nml(&stamp)).expect("the export parses");

    // Into a fresh library.
    let (mut target, _target_dir) = library();
    let no_offset = |_: &Path| 0.0_f64;
    let options = NmlImportOptions { style: style(), offset_ms: &no_offset };
    let report = import(&mut target, &document, &options, &mut |_, _| {}).unwrap();
    assert_eq!((report.imported, report.existing), (2, 0), "{report:?}");

    let a_again = target.track_id_at(&one).unwrap().expect("the first track came back");
    let b_again = target.track_id_at(&two).unwrap().expect("the second track came back");
    let (before, after) = (details(&source, &a), details(&target, &a_again));
    let text = |d: &TrackDetails| {
        [&d.title, &d.artist, &d.album, &d.genre, &d.label, &d.remixer, &d.composer, &d.comment, &d.color, &d.key]
            .map(|value| value.to_owned())
    };
    let numbers = |d: &TrackDetails| (d.track_number, d.play_count, d.year, d.rating, d.bpm_x100);
    assert_eq!(text(&after), text(&before));
    assert_eq!(numbers(&after), numbers(&before));
    assert_eq!(numbers(&before), (5, 7, 2019, 3, 12_800));
    assert_eq!(details(&target, &b_again).title, "Second");

    assert_eq!(cues(&target, &a_again), cues(&source, &a));
    assert_eq!(cues(&source, &a).len(), 5);
    assert_eq!(members(&target, "Round trip"), vec![b_again, a_again]);
}
