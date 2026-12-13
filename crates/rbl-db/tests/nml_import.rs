//! Importing a Traktor collection, against a fixture with the real schema.
//!
//! Every test builds its own library and audio files in tempdirs; nothing
//! here can reach the installed library or a real Traktor collection. The
//! collections are written by hand around `location_of` of the temp files.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use rbl_core::nml::location::location_of;
use rbl_core::nml::tree::escape_attr;
use rbl_core::nml::{NmlDocument, PathStyle};
use rbl_db::details::{track_details, TrackDetails};
use rbl_db::fixture::{self, Shape};
use rbl_db::nml::{import, NmlImportOptions, NmlImportReport};
use rbl_db::write::{TrackField, Writer, ROOT};
use rusqlite::params;

struct Fixture {
    // Dropped first, so the library is closed before its folder goes.
    writer: Writer,
    audio: tempfile::TempDir,
    _dir: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let location = fixture::build(dir.path(), Shape::default()).expect("build the fixture");
    let writer = Writer::open(location, dir.path().join("backups")).expect("open for writing");
    Fixture { writer, audio: tempfile::tempdir().unwrap(), _dir: dir }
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

fn escaped(text: &str) -> String {
    let mut out = String::new();
    escape_attr(text, &mut out);
    out
}

/// The `PRIMARYKEY` a collection names a file by, escaped for an attribute.
fn key(path: &Path) -> String {
    escaped(&location_of(&path.to_string_lossy(), style()).unwrap().primary_key())
}

/// An `ENTRY` for a file: `attributes` on the entry, `children` after its `LOCATION`.
fn entry(path: &Path, attributes: &str, children: &str) -> String {
    let place = location_of(&path.to_string_lossy(), style()).unwrap();
    format!(
        r#"<ENTRY {attributes}><LOCATION DIR="{}" FILE="{}" VOLUME="{}"></LOCATION>{children}</ENTRY>"#,
        escaped(&place.dir),
        escaped(&place.file),
        escaped(&place.volume),
    )
}

/// A `CUE_V2`; `hotcue` -1 is a memory cue.
fn cue(kind: u8, start_ms: f64, len_ms: f64, hotcue: i32, name: &str) -> String {
    format!(
        r#"<CUE_V2 NAME="{name}" DISPL_ORDER="0" TYPE="{kind}" START="{start_ms:.6}" LEN="{len_ms:.6}" REPEATS="-1" HOTCUE="{hotcue}"></CUE_V2>"#
    )
}

fn playlist(name: &str, keys: &[String]) -> String {
    let entries: String =
        keys.iter().map(|key| format!(r#"<ENTRY><PRIMARYKEY TYPE="TRACK" KEY="{key}"></PRIMARYKEY></ENTRY>"#)).collect();
    format!(
        r#"<NODE TYPE="PLAYLIST" NAME="{name}"><PLAYLIST ENTRIES="{}" TYPE="LIST" UUID="00000000000000000000000000000000">{entries}</PLAYLIST></NODE>"#,
        keys.len()
    )
}

fn folder(name: &str, nodes: &str) -> String {
    format!(r#"<NODE TYPE="FOLDER" NAME="{name}"><SUBNODES>{nodes}</SUBNODES></NODE>"#)
}

fn collection(entries: &[String], nodes: &str) -> NmlDocument {
    let text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\" ?>\n<NML VERSION=\"20\"><HEAD PROGRAM=\"Traktor\"></HEAD><COLLECTION ENTRIES=\"{}\">{}</COLLECTION><PLAYLISTS>{}</PLAYLISTS></NML>",
        entries.len(),
        entries.concat(),
        folder("$ROOT", nodes),
    );
    NmlDocument::parse(&text).expect("a collection")
}

/// One track with every tag, a grid and cues of each kind, and one with a
/// title only, both in `Sets/Warm up`.
fn full_collection(one: &Path, two: &Path) -> NmlDocument {
    let children = [
        r#"<ALBUM TRACK="3" TITLE="Album"></ALBUM>"#.to_owned(),
        r#"<INFO GENRE="House" LABEL="Label" COMMENT="line one&#xA;line two" KEY="Am" PLAYCOUNT="4" RELEASE_DATE="2017/1/1" RANKING="204" COLOR="4" REMIXER="Remixer" PRODUCER="Producer"></INFO>"#.to_owned(),
        r#"<TEMPO BPM="122.000000" BPM_QUALITY="100.000000"></TEMPO>"#.to_owned(),
        r#"<MUSICAL_KEY VALUE="21"></MUSICAL_KEY>"#.to_owned(),
        r#"<CUE_V2 NAME="AutoGrid" DISPL_ORDER="0" TYPE="4" START="25.000000" LEN="0.000000" REPEATS="-1" HOTCUE="-1"><GRID BPM="122.000000"></GRID></CUE_V2>"#.to_owned(),
        cue(0, 1000.0, 0.0, 0, "Drop"),
        cue(5, 2000.0, 1500.0, 1, "n.n."),
        cue(0, 3000.0, 0.0, 4, "n.n."),
        cue(0, 4000.0, 0.0, -1, "n.n."),
        cue(5, 5000.0, 500.0, -1, "Break"),
    ]
    .concat();
    let first = entry(one, r#"TITLE="Eight Cues" ARTIST="Test &amp; Co""#, &children);
    let second = entry(two, r#"TITLE="Second""#, "");
    collection(&[first, second], &folder("Sets", &playlist("Warm up", &[key(one), key(two)])))
}

impl Fixture {
    fn wav(&self, name: &str) -> PathBuf {
        let path = self.audio.path().join(name);
        write_wav(&path, 2);
        path
    }

    fn import(&mut self, document: &NmlDocument) -> NmlImportReport {
        self.import_with(document, &|_: &Path| 0.0_f64)
    }

    fn import_with(&mut self, document: &NmlDocument, offset_ms: &dyn Fn(&Path) -> f64) -> NmlImportReport {
        let options = NmlImportOptions { style: style(), offset_ms };
        import(&mut self.writer, document, &options, &mut |_, _| {}).unwrap()
    }

    fn id(&self, path: &Path) -> String {
        self.writer.track_id_at(path).unwrap().expect("the track is in the library")
    }

    fn details(&self, path: &Path) -> TrackDetails {
        track_details(self.writer.library().connection(), &self.id(path)).unwrap().expect("details")
    }

    /// `(Kind, InMsec, OutMsec or -1, Comment)` of a track's live cues, by kind, start and end.
    fn cues(&self, path: &Path) -> Vec<(i64, i64, i64, String)> {
        let mut stmt = self
            .writer
            .library()
            .connection()
            .prepare(
                "SELECT Kind, InMsec, COALESCE(OutMsec, -1), COALESCE(Comment, '') FROM djmdCue
                 WHERE ContentID = ?1 AND rb_local_deleted = 0 ORDER BY Kind, InMsec, COALESCE(OutMsec, -1)",
            )
            .unwrap();
        stmt.query_map(params![self.id(path)], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?))
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
    }

    /// The tracks of the live playlists with this name, in order.
    fn members(&self, name: &str) -> Vec<String> {
        let mut stmt = self
            .writer
            .library()
            .connection()
            .prepare(
                "SELECT s.ContentID FROM djmdSongPlaylist s JOIN djmdPlaylist p ON p.ID = s.PlaylistID
                 WHERE p.Name = ?1 AND p.rb_local_deleted = 0 AND s.rb_local_deleted = 0 ORDER BY s.TrackNo",
            )
            .unwrap();
        stmt.query_map(params![name], |r| r.get::<_, String>(0)).unwrap().map(|r| r.unwrap()).collect()
    }

    fn one<T: rusqlite::types::FromSql>(&self, sql: &str) -> T {
        self.writer.library().connection().query_row(sql, [], |r| r.get(0)).unwrap()
    }
}

// In a module so the CI filter `nml` selects every test here by its path.
mod nml_import {
    use super::*;

    #[test]
    fn a_traktor_collection_imports_new_tracks_with_cues_loops_and_playlists() {
        let mut f = fixture();
        let one = f.wav("One.wav");
        let two = f.wav("Two.wav");
        let report = f.import(&full_collection(&one, &two));

        assert_eq!(report.skipped, Vec::<String>::new());
        assert_eq!((report.imported, report.existing), (2, 0));
        // Title, artist, album, track number, genre, label, remixer, composer,
        // play count, year, comment, rating, colour, key and BPM; then a title.
        assert_eq!(report.fields_filled, 16);
        assert_eq!((report.cues_added, report.loops_added, report.cues_already_there, report.hot_cues_as_memory), (3, 2, 0, 0));
        assert_eq!(report.grids_not_imported, 1);
        assert_eq!((report.folders_created, report.playlists_created, report.playlist_tracks_added), (1, 1, 2));
        let titles: Vec<&str> = report.tracks.iter().map(|(_, title)| title.as_str()).collect();
        assert_eq!(titles, vec!["Eight Cues", "Second"]);

        let d = f.details(&one);
        assert_eq!((d.title.as_str(), d.artist.as_str(), d.album.as_str(), d.track_number), ("Eight Cues", "Test & Co", "Album", 3));
        assert_eq!((d.genre.as_str(), d.label.as_str(), d.remixer.as_str(), d.composer.as_str()), ("House", "Label", "Remixer", "Producer"));
        assert_eq!((d.play_count, d.year, d.comment.as_str()), (4, 2017, "line one\nline two"));
        // Traktor colour 4 is rekordbox's Green, ColorID 5.
        assert_eq!((d.rating, d.color.as_str(), d.key.as_str(), d.bpm_x100), (4, "5", "Am", 12_200));
        assert_eq!(f.details(&two).title, "Second");

        // Hot cues 0, 1 and 4 land on slots A, B and E (kind 6); placeholder
        // names stay unnamed.
        assert_eq!(
            f.cues(&one),
            vec![
                (0, 4000, -1, String::new()),
                (0, 5000, 5500, "Break".to_owned()),
                (1, 1000, -1, "Drop".to_owned()),
                (2, 2000, 3500, String::new()),
                (6, 3000, -1, String::new()),
            ]
        );

        let sets: String = f.one("SELECT ID FROM djmdPlaylist WHERE Name = 'Sets' AND Attribute = 1 AND rb_local_deleted = 0");
        let parent: String = f.one("SELECT ParentID FROM djmdPlaylist WHERE Name = 'Warm up' AND rb_local_deleted = 0");
        assert_eq!(parent, sets);
        assert_eq!(f.members("Warm up"), vec![f.id(&one), f.id(&two)]);
    }

    #[test]
    fn an_existing_track_keeps_its_fields_and_only_gets_missing_ones() {
        let mut f = fixture();
        let one = f.wav("Mine.wav");
        let id = f.writer.import_file(&one).unwrap();
        f.writer.set_field(&id, TrackField::Title, "Mine").unwrap();
        f.writer.set_rating(&id, 2).unwrap();
        f.writer.set_comment(&id, "keep").unwrap();

        let document = collection(
            &[entry(&one, r#"TITLE="Theirs""#, r#"<INFO GENRE="Techno" COMMENT="theirs" RANKING="255" COLOR="1"></INFO>"#)],
            "",
        );
        let report = f.import(&document);

        assert_eq!((report.imported, report.existing, report.fields_filled), (0, 1, 2));
        assert!(report.tracks.is_empty());
        let d = f.details(&one);
        assert_eq!((d.title.as_str(), d.rating, d.comment.as_str()), ("Mine", 2, "keep"));
        // Traktor colour 1 is rekordbox's Red, ColorID 2.
        assert_eq!((d.genre.as_str(), d.color.as_str()), ("Techno", "2"));
    }

    #[test]
    fn a_cue_already_within_five_ms_is_not_added_again() {
        let mut f = fixture();
        let one = f.wav("Cues.wav");
        let id = f.writer.import_file(&one).unwrap();
        f.writer.add_cue(&id, 1, 1000).unwrap();
        f.writer.add_cue(&id, 0, 8000).unwrap();
        f.writer.add_loop(&id, 0, 9000, 10_000, 0).unwrap();

        let cues = [
            cue(0, 1004.0, 0.0, 0, "n.n."),     // hot cue A, 4 ms off: there
            cue(0, 7996.0, 0.0, -1, "n.n."),    // memory cue, 4 ms off: there
            cue(5, 9003.0, 1000.0, -1, "n.n."), // loop, both ends 3 ms off: there
            cue(0, 8006.0, 0.0, -1, "n.n."),    // 6 ms off: new
            cue(5, 9000.0, 1010.0, -1, "n.n."), // its end 10 ms off: a new loop
            cue(0, 9000.0, 0.0, -1, "n.n."),    // a cue where only a loop starts: new
        ]
        .concat();
        let report = f.import(&collection(&[entry(&one, r#"TITLE="Cues""#, &cues)], ""));

        assert_eq!((report.cues_already_there, report.cues_added, report.loops_added), (3, 2, 1));
        assert_eq!(
            f.cues(&one),
            vec![
                (0, 8000, -1, String::new()),
                (0, 8006, -1, String::new()),
                (0, 9000, -1, String::new()),
                (0, 9000, 10_000, String::new()),
                (0, 9000, 10_010, String::new()),
                (1, 1000, -1, String::new()),
            ]
        );
    }

    #[test]
    fn a_hot_cue_on_an_occupied_slot_becomes_a_memory_cue() {
        let mut f = fixture();
        let one = f.wav("Slots.wav");
        let id = f.writer.import_file(&one).unwrap();
        f.writer.add_cue(&id, 1, 500).unwrap(); // A
        f.writer.add_cue(&id, 5, 2000).unwrap(); // D

        let cues = [
            cue(0, 3000.0, 0.0, 0, "Moved"), // A holds another cue: a memory cue
            cue(0, 2002.0, 0.0, 3, "n.n."), // D holds this one already
            cue(0, 4000.0, 0.0, 1, "n.n."), // B is free
        ]
        .concat();
        let report = f.import(&collection(&[entry(&one, r#"TITLE="Slots""#, &cues)], ""));

        assert_eq!((report.cues_added, report.hot_cues_as_memory, report.cues_already_there), (2, 1, 1));
        assert_eq!(
            f.cues(&one),
            vec![
                (0, 3000, -1, "Moved".to_owned()),
                (1, 500, -1, String::new()),
                (2, 4000, -1, String::new()),
                (5, 2000, -1, String::new()),
            ]
        );
    }

    #[test]
    fn an_existing_playlist_only_gets_its_missing_tracks_appended() {
        let mut f = fixture();
        let a = f.wav("A.wav");
        let b = f.wav("B.wav");
        let c = f.wav("C.wav");
        let id_a = f.writer.import_file(&a).unwrap();
        let id_b = f.writer.import_file(&b).unwrap();
        let list = f.writer.create_playlist("Warm up", ROOT).unwrap();
        f.writer.add_tracks(&list, std::slice::from_ref(&id_b)).unwrap();

        let document = collection(
            &[entry(&a, r#"TITLE="A""#, ""), entry(&b, r#"TITLE="B""#, ""), entry(&c, r#"TITLE="C""#, "")],
            &playlist("Warm up", &[key(&a), key(&b), key(&c)]),
        );
        let report = f.import(&document);

        assert_eq!((report.imported, report.existing), (1, 2));
        assert_eq!((report.playlists_created, report.playlist_tracks_added), (0, 2));
        assert_eq!(f.one::<i64>("SELECT COUNT(*) FROM djmdPlaylist WHERE Name = 'Warm up' AND rb_local_deleted = 0"), 1);
        // The library's own order first, the missing tracks after it.
        assert_eq!(f.members("Warm up"), vec![id_b, id_a, f.id(&c)]);
    }

    #[test]
    fn the_traktor_offset_is_subtracted_from_imported_positions() {
        let mut f = fixture();
        let one = f.wav("Offset.wav");
        let cues = [
            cue(0, 1026.0, 0.0, 0, "n.n."),
            cue(5, 2026.0, 500.0, -1, "n.n."),
            // Before the offset: clamped to the start.
            cue(0, 10.0, 0.0, -1, "n.n."),
        ]
        .concat();
        let document = collection(&[entry(&one, r#"TITLE="Offset""#, &cues)], "");
        let file = one.clone();
        let report = f.import_with(&document, &move |path: &Path| if path == file.as_path() { 26.0 } else { 0.0 });

        assert_eq!((report.cues_added, report.loops_added), (2, 1));
        assert_eq!(
            f.cues(&one),
            vec![(0, 0, -1, String::new()), (0, 2000, 2500, String::new()), (1, 1000, -1, String::new())]
        );
    }

    #[test]
    fn importing_the_same_collection_twice_adds_nothing_the_second_time() {
        let mut f = fixture();
        let one = f.wav("One.wav");
        let two = f.wav("Two.wav");
        let document = full_collection(&one, &two);
        let first = f.import(&document);
        assert_eq!(first.imported, 2);

        let again = f.import(&document);
        assert_eq!(
            again,
            NmlImportReport { existing: 2, cues_already_there: 5, grids_not_imported: 1, ..NmlImportReport::default() }
        );
        assert_eq!(f.cues(&one).len(), 5);
        assert_eq!(f.members("Warm up").len(), 2);
        assert_eq!(f.one::<i64>("SELECT COUNT(*) FROM djmdPlaylist WHERE Name IN ('Sets', 'Warm up') AND rb_local_deleted = 0"), 2);
    }

    #[test]
    fn smart_lists_and_traktor_system_playlists_are_skipped() {
        let mut f = fixture();
        let one = f.wav("Kept.wav");
        let nodes = [
            playlist("_LOOPS", &[]),
            playlist("_RECORDINGS", &[]),
            r#"<NODE TYPE="PLAYLIST" NAME="Smart"><SMARTLIST UUID="aa"><SEARCH_EXPRESSION VERSION="1" QUERY="$BPM &gt; 120"></SEARCH_EXPRESSION></SMARTLIST></NODE>"#.to_owned(),
            playlist("Kept", &[key(&one)]),
        ]
        .concat();
        let report = f.import(&collection(&[entry(&one, r#"TITLE="Kept""#, "")], &nodes));

        assert_eq!(report.smart_lists_skipped, vec!["Smart".to_owned()]);
        assert_eq!((report.playlists_created, report.playlist_tracks_added), (1, 1));
        assert_eq!(
            f.one::<i64>("SELECT COUNT(*) FROM djmdPlaylist WHERE Name IN ('_LOOPS', '_RECORDINGS', 'Smart') AND rb_local_deleted = 0"),
            0
        );
        assert_eq!(f.members("Kept"), vec![f.id(&one)]);
    }

    #[test]
    fn a_missing_file_is_skipped_and_reported() {
        let mut f = fixture();
        let here = f.wav("Here.wav");
        let gone = f.audio.path().join("gone.wav");
        // A volume that is no drive letter here, or no mounted disk on macOS.
        let elsewhere = r#"<ENTRY TITLE="Elsewhere"><LOCATION DIR="/:Music/:" FILE="elsewhere.mp3" VOLUME="Elsewhere HD"></LOCATION></ENTRY>"#;
        let document = collection(
            &[elsewhere.to_owned(), entry(&gone, r#"TITLE="Gone" ARTIST="Nobody""#, ""), entry(&here, r#"TITLE="Here""#, "")],
            &playlist("Both", &[key(&gone), key(&here)]),
        );

        let mut seen = Vec::new();
        let no_offset = |_: &Path| 0.0_f64;
        let options = NmlImportOptions { style: style(), offset_ms: &no_offset };
        let report = import(&mut f.writer, &document, &options, &mut |done, total| seen.push((done, total))).unwrap();

        assert_eq!(seen, vec![(1, 3), (2, 3), (3, 3)]);
        assert_eq!((report.imported, report.skipped.len()), (1, 2));
        assert!(report.skipped[0].starts_with("Elsewhere: "), "{:?}", report.skipped);
        assert!(report.skipped[1].starts_with("Nobody — Gone: "), "{:?}", report.skipped);
        assert!(report.skipped[1].contains("gone.wav"), "{:?}", report.skipped);
        assert_eq!(f.members("Both"), vec![f.id(&here)]);
    }

    #[test]
    fn traktors_automatic_auto_grid_cue_is_not_imported() {
        let mut f = fixture();
        let one = f.wav("Grid.wav");
        let cues = [
            r#"<CUE_V2 NAME="AutoGrid" DISPL_ORDER="0" TYPE="4" START="25.000000" LEN="0.000000" REPEATS="-1" HOTCUE="-1"><GRID BPM="122.000000"></GRID></CUE_V2>"#.to_owned(),
            cue(0, 25.0, 0.0, 0, "AutoGrid"),  // Traktor's own, on the grid: left out
            cue(0, 28.0, 0.0, -1, "autogrid"), // any case: left out
            cue(0, 500.0, 0.0, 1, "AutoGrid"), // far from the grid: left out
            cue(1, 900.0, 0.0, 3, " AutoGrid "), // another type, padded: left out
            cue(0, 25.0, 0.0, 2, "Intro"),     // on the grid but named by the DJ
        ]
        .concat();
        let report = f.import(&collection(&[entry(&one, r#"TITLE="Grid""#, &cues)], ""));

        assert_eq!((report.auto_grid_cues_skipped, report.cues_added), (4, 1));
        assert_eq!(f.cues(&one), vec![(3, 25, -1, "Intro".to_owned())]);
    }

    #[test]
    fn a_hot_cue_on_a_free_slot_is_not_added_over_the_same_memory_cue() {
        let mut f = fixture();
        let one = f.wav("Free.wav");
        let id = f.writer.import_file(&one).unwrap();
        f.writer.add_cue(&id, 0, 1000).unwrap();

        let report = f.import(&collection(&[entry(&one, r#"TITLE="Free""#, &cue(0, 1002.0, 0.0, 0, "n.n."))], ""));

        assert_eq!((report.cues_already_there, report.cues_added), (1, 0));
        assert_eq!(f.cues(&one), vec![(0, 1000, -1, String::new())]);
    }

    #[test]
    fn a_hot_cue_past_slot_h_becomes_a_memory_cue() {
        let mut f = fixture();
        let one = f.wav("Nine.wav");
        let report = f.import(&collection(&[entry(&one, r#"TITLE="Nine""#, &cue(0, 1500.0, 0.0, 9, "n.n."))], ""));

        assert_eq!(report.cues_added, 1);
        assert_eq!(f.cues(&one), vec![(0, 1500, -1, String::new())]);
    }

    #[test]
    fn an_existing_track_keeps_its_numbers_key_colour_and_bpm() {
        let mut f = fixture();
        let one = f.wav("Filled.wav");
        let id = f.writer.import_file(&one).unwrap();
        f.writer.set_field(&id, TrackField::TrackNumber, "7").unwrap();
        f.writer.set_field(&id, TrackField::PlayCount, "9").unwrap();
        f.writer.set_field(&id, TrackField::Year, "2001").unwrap();
        f.writer.ensure_detected_key("Gm").unwrap();
        f.writer.set_field(&id, TrackField::Key, "Gm").unwrap();
        f.writer.set_color(&id, Some("3")).unwrap();
        f.writer.set_bpm_x100(&id, 12_345).unwrap();

        let children = r#"<ALBUM TRACK="3"></ALBUM><INFO PLAYCOUNT="4" RELEASE_DATE="2017/1/1" COLOR="4"></INFO><TEMPO BPM="122.000000"></TEMPO><MUSICAL_KEY VALUE="21"></MUSICAL_KEY>"#;
        let report = f.import(&collection(&[entry(&one, r#"MODIFIED_DATE="2026/12/13""#, children)], ""));

        assert_eq!((report.existing, report.fields_filled, report.skipped.len()), (1, 0, 0));
        let d = f.details(&one);
        assert_eq!((d.track_number, d.play_count, d.year), (7, 9, 2001));
        assert_eq!((d.key.as_str(), d.color.as_str(), d.bpm_x100), ("Gm", "3", 12_345));
    }

    #[test]
    fn only_a_bpm_from_20_to_400_is_imported() {
        let mut f = fixture();
        let tempos = [("Slow.wav", "19.990000"), ("Low.wav", "20.000000"), ("High.wav", "400.000000"), ("Fast.wav", "400.010000")];
        let paths: Vec<PathBuf> = tempos.iter().map(|(name, _)| f.wav(name)).collect();
        let entries: Vec<String> = paths
            .iter()
            .zip(tempos)
            .map(|(path, (_, bpm))| entry(path, r#"TITLE="Tempo""#, &format!(r#"<TEMPO BPM="{bpm}"></TEMPO>"#)))
            .collect();
        f.import(&collection(&entries, ""));

        let bpms: Vec<u32> = paths.iter().map(|path| f.details(path).bpm_x100).collect();
        assert_eq!(bpms, vec![0, 2000, 40_000, 0]);
    }

    #[cfg(windows)]
    #[test]
    fn a_path_that_differs_only_in_case_is_the_same_track() {
        let mut f = fixture();
        let one = f.wav("Case.wav");
        f.writer.import_file(&one).unwrap();

        let shouted = one.with_file_name("CASE.WAV");
        let report = f.import(&collection(&[entry(&shouted, r#"TITLE="Case""#, "")], ""));

        assert_eq!((report.imported, report.existing), (0, 1));
        assert_eq!(f.one::<i64>("SELECT COUNT(*) FROM djmdContent WHERE rb_local_deleted = 0 AND FolderPath LIKE '%Case.wav'"), 1);
    }
}
