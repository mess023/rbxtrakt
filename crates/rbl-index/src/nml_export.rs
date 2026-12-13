//! The collection as a Traktor NML document: every track with its tags,
//! cues, loops and beat grid, and the playlist tree.
//!
//! Positions move from rekordbox's timeline to Traktor's by each file's
//! offset (`rbl_core::mpeg::traktor_offset_ms`). Hot cues A to H keep their
//! slot; Traktor has eight, so I to P become memory cues. An intelligent
//! playlist is written as the tracks its rule admits now. The grid and the
//! offset come from outside (`timing`): reading the analysis files is file
//! I/O, which this crate leaves to its caller.

use std::collections::HashMap;

use rbl_core::nml::{
    location::location_of, musical_key_value, nml_date, traktor_colour, CueKind, GridMarker, NmlCue, NmlDocument,
    NmlNode, NmlStamp, NmlTrack, PathStyle, TrackTiming,
};

use crate::{Library, Playlists, Row, TrackSource};

/// Hot cues Traktor has slots for.
const TRAKTOR_HOT_CUES: u32 = 8;

/// What the export needs besides the index.
pub struct NmlExportInput<'a> {
    pub style: PathStyle<'a>,
    pub stamp: &'a NmlStamp,
    /// Committed keys by track id (`xml_export::read_committed_keys`); a
    /// track missing here uses the index's key.
    pub keys: &'a HashMap<u64, String>,
    /// `djmdCue.Comment` by cue id (`rbl_db::nml_source::cue_names`).
    pub cue_names: &'a HashMap<u32, String>,
    /// `VOLUMEID` by `VOLUME` (`D:` → `1a2b3c4d`); a volume missing here gets
    /// none, which a merge fills from the collection.
    pub volume_ids: &'a HashMap<String, String>,
    /// Write `LOCK="1"` on tracks with a grid, so Traktor's analysis keeps it.
    pub lock_grids: bool,
}

/// What an export wrote and left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NmlExportReport {
    pub tracks: usize,
    pub with_grid: usize,
    pub hot_cues_as_memory: usize,
    pub playlists: usize,
    /// One line per track left out, saying why (`Title: no file path`).
    pub skipped: Vec<String>,
}

/// The whole index as a document. `timing` gives each row's grid and offset.
pub fn export_nml(
    lib: &Library,
    input: &NmlExportInput<'_>,
    timing: &dyn Fn(Row) -> TrackTiming,
) -> (NmlDocument, NmlExportReport) {
    let mut report = NmlExportReport::default();
    let mut tracks = Vec::with_capacity(lib.len());
    // Each row's primary key, for the playlists; `None` for a row left out.
    let mut keys: Vec<Option<String>> = vec![None; lib.len()];
    for row in 0..u32::try_from(lib.len()).unwrap_or(u32::MAX) {
        let i = row as usize;
        let path = lib.folder_path.get(i);
        let Some(mut location) = location_of(path, input.style) else {
            report.skipped.push(skip_reason(lib, row, path));
            continue;
        };
        location.volume_id = input.volume_ids.get(&location.volume).cloned().unwrap_or_default();
        let track = track_of_row(lib, row, location, input, &timing(row), &mut report);
        if let Some(slot) = keys.get_mut(i) {
            *slot = Some(track.location.primary_key());
        }
        if !track.grid.is_empty() {
            report.with_grid += 1;
        }
        tracks.push(track);
    }
    report.tracks = tracks.len();
    let playlists = playlist_tree(lib, &keys, &mut report);
    (NmlDocument { tracks, playlists }, report)
}

fn skip_reason(lib: &Library, row: Row, path: &str) -> String {
    let i = row as usize;
    let title = lib.title.get(i);
    let label = if title.is_empty() { format!("Track {}", lib.ids.get(i).copied().unwrap_or(0)) } else { title.to_owned() };
    if path.is_empty() {
        format!("{label}: no file path")
    } else {
        format!("{label}: {path} is not a path on a local disk")
    }
}

fn track_of_row(
    lib: &Library,
    row: Row,
    location: rbl_core::nml::NmlLocation,
    input: &NmlExportInput<'_>,
    timing: &TrackTiming,
    report: &mut NmlExportReport,
) -> NmlTrack {
    let i = row as usize;
    let id = lib.ids.get(i).copied().unwrap_or(0);
    let key_text = input.keys.get(&id).map_or_else(|| lib.key_name(row), String::as_str);
    let key = musical_key_value(key_text);
    let grid: Vec<GridMarker> = timing
        .grid
        .iter()
        .map(|marker| GridMarker { start_ms: shifted(marker.start_ms, timing.offset_ms), bpm: marker.bpm })
        .collect();
    let bpm_x100 = lib.bpm_x100.get(i).copied().unwrap_or(0);
    let stored_bpm = f64::from(bpm_x100) / 100.0;
    let bpm = grid.first().map(|marker| marker.bpm).or((bpm_x100 > 0).then_some(stored_bpm));
    let lock = input.lock_grids && !grid.is_empty();
    let cues = cues_of(lib, row, input.cue_names, timing.offset_ms, report);
    NmlTrack {
        location,
        title: lib.title.get(i).to_owned(),
        artist: lib.artist_name(row).to_owned(),
        album: lib.album_name(row).to_owned(),
        track_number: lib.track_number.get(i).copied().unwrap_or(0),
        genre: lib.genre_name(row).to_owned(),
        label: lib.label_name(row).to_owned(),
        comment: lib.comment.get(i).to_owned(),
        // `search_extra`: composer, album artist, remixer, original artist, mix name.
        remixer: lib.search_extra[2].get(i).to_owned(),
        producer: lib.search_extra[0].get(i).to_owned(),
        mix: lib.search_extra[4].get(i).to_owned(),
        rating: lib.rating.get(i).copied().unwrap_or(0).min(5),
        colour: traktor_colour(lib.color.get(i).copied().unwrap_or(0)),
        key,
        key_text: if key.is_some() { key_text.to_owned() } else { String::new() },
        bpm,
        grid,
        cues,
        play_count: u32::from(lib.play_count.get(i).copied().unwrap_or(0)),
        playtime_sec: lib.length_sec.get(i).copied().unwrap_or(0),
        import_date: nml_date(lib.date_added.get(i)),
        release_year: lib.year.get(i).copied().unwrap_or(0),
        bitrate_bps: lib.bitrate.get(i).copied().unwrap_or(0).saturating_mul(1000),
        file_size_kib: lib.file_size.get(i).copied().unwrap_or(0) / 1024,
        lock,
    }
}

/// The track's cues on Traktor's timeline: hot cues A to H in their slots,
/// then memory cues, I to P among them. A memory cue that repeats a written
/// hot cue (within a millisecond, both cues or both loops) is left out.
fn cues_of(
    lib: &Library,
    row: Row,
    names: &HashMap<u32, String>,
    offset_ms: f64,
    report: &mut NmlExportReport,
) -> Vec<NmlCue> {
    let mut hot = Vec::new();
    // Memory cues, and whether each was a hot cue past H.
    let mut memory: Vec<(NmlCue, bool)> = Vec::new();
    for cue in lib.cues_of(row) {
        let is_loop = cue.out_ms > cue.position_ms;
        let slot = cue.hot_letter().map(|letter| u32::from(letter) - u32::from('A'));
        let hotcue = slot.filter(|slot| *slot < TRAKTOR_HOT_CUES).and_then(|slot| u8::try_from(slot).ok());
        let written = NmlCue {
            name: if cue.id == 0 { String::new() } else { names.get(&cue.id).cloned().unwrap_or_default() },
            kind: if is_loop { CueKind::Loop } else { CueKind::Cue },
            start_ms: shifted(f64::from(cue.position_ms), offset_ms),
            len_ms: if is_loop { f64::from(cue.out_ms - cue.position_ms) } else { 0.0 },
            hotcue,
        };
        if hotcue.is_some() {
            hot.push(written);
        } else {
            memory.push((written, slot.is_some()));
        }
    }
    memory.retain(|(cue, _)| {
        !hot.iter().any(|hot_cue| {
            (hot_cue.start_ms - cue.start_ms).abs() <= 1.0 && (hot_cue.kind == CueKind::Loop) == (cue.kind == CueKind::Loop)
        })
    });
    report.hot_cues_as_memory += memory.iter().filter(|(_, was_hot)| *was_hot).count();
    hot.extend(memory.into_iter().map(|(cue, _)| cue));
    hot
}

/// A rekordbox position on Traktor's timeline; never before the start.
fn shifted(rekordbox_ms: f64, offset_ms: f64) -> f64 {
    (rekordbox_ms + offset_ms).max(0.0)
}

/// The playlist tree in `Seq` order, as the XML export walks it: folders and
/// playlists, an intelligent playlist as the tracks it admits now. Histories
/// are not exported.
fn playlist_tree(lib: &Library, keys: &[Option<String>], report: &mut NmlExportReport) -> Vec<NmlNode> {
    let playlists = lib.playlists();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); playlists.len()];
    let mut roots: Vec<usize> = Vec::new();
    for index in 0..playlists.len() {
        match playlists.parent.get(index).copied() {
            Some(parent) if parent != crate::NO_ID && (parent as usize) < playlists.len() => {
                if let Some(bucket) = children.get_mut(parent as usize) {
                    bucket.push(index);
                }
            }
            _ => roots.push(index),
        }
    }
    let tree = Tree { lib, playlists: &playlists, children: &children, keys };
    // A visited set, as the tree command keeps: a corrupt parent cycle must
    // not be walked for ever.
    let mut visited = vec![false; playlists.len()];
    roots.iter().filter_map(|&index| tree.node(index, &mut visited, report)).collect()
}

/// What walking the playlist tree reads.
struct Tree<'a> {
    lib: &'a Library,
    playlists: &'a Playlists,
    children: &'a [Vec<usize>],
    keys: &'a [Option<String>],
}

impl Tree<'_> {
    fn node(&self, index: usize, visited: &mut [bool], report: &mut NmlExportReport) -> Option<NmlNode> {
        let seen = visited.get_mut(index)?;
        if *seen {
            return None;
        }
        *seen = true;
        let name = self.playlists.name(index).to_owned();
        if self.playlists.is_folder(index) {
            let below = self.children.get(index).map_or(&[][..], Vec::as_slice);
            let children = below.iter().filter_map(|&child| self.node(child, visited, report)).collect();
            return Some(NmlNode::Folder { name, children });
        }
        let source = if self.playlists.is_smart(index) {
            TrackSource::SmartPlaylist(index)
        } else {
            TrackSource::Playlist(index)
        };
        // Unlocked: the caller holds the playlists guard.
        let keys = self
            .lib
            .source_rows_unlocked(self.playlists, &source)
            .into_iter()
            .filter_map(|row| self.keys.get(row as usize).and_then(Option::as_ref).cloned())
            .collect();
        let id = self.playlists.ids.get(index).copied().unwrap_or(0);
        report.playlists += 1;
        // Deterministic: "rbxtrakt" in hex, then the playlist id.
        Some(NmlNode::Playlist { name, uuid: format!("7262787472616b74{id:016x}"), keys })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::testing::{add_folder, add_playlist, add_smart_playlist, library_from, TestTrack};
    use crate::Cue;

    const CRAZY: &str = "D:\\Music\\DJ\\Live\\Beyoncé & Jay-Z — \"Crazy\" <Live>.mp3";

    fn stamp() -> NmlStamp {
        NmlStamp { date: "2026/12/13".to_owned(), time: 4000, iso: "2026-12-13T01:06:40".to_owned() }
    }

    fn hot(letter: char, position_ms: u32) -> Cue {
        Cue { id: 0, position_ms, out_ms: 0, kind: Cue::kind_of_letter(letter).unwrap(), colour: 0, memory_colour: None }
    }

    fn memory(position_ms: u32, out_ms: u32) -> Cue {
        Cue { id: 0, position_ms, out_ms, kind: Cue::MEMORY, colour: 0, memory_colour: None }
    }

    /// Runs the export with the given maps and no grid or offset unless `timing` gives one.
    struct Fixture {
        stamp: NmlStamp,
        keys: HashMap<u64, String>,
        cue_names: HashMap<u32, String>,
        volume_ids: HashMap<String, String>,
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                stamp: stamp(),
                keys: HashMap::new(),
                cue_names: HashMap::new(),
                volume_ids: HashMap::from([("D:".to_owned(), "1a2b3c4d".to_owned())]),
            }
        }

        fn export(&self, lib: &Library, timing: &dyn Fn(Row) -> TrackTiming) -> (NmlDocument, NmlExportReport) {
            let input = NmlExportInput {
                style: PathStyle::Windows,
                stamp: &self.stamp,
                keys: &self.keys,
                cue_names: &self.cue_names,
                volume_ids: &self.volume_ids,
                lock_grids: true,
            };
            export_nml(lib, &input, timing)
        }
    }

    fn no_timing(_: Row) -> TrackTiming {
        TrackTiming::default()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn every_track_becomes_an_entry_with_its_location_and_tags() {
        let lib = library_from(&[TestTrack {
            id: 7,
            title: "Crazy",
            artist: "Beyoncé & Jay-Z",
            album: "Live",
            composer: "Writer",
            remixer: "Remixer",
            mix_name: "Extended Mix",
            label: "Label",
            genre: "R&B",
            comment: "two\nlines",
            bpm_x100: 12_850,
            length_sec: 240,
            rating: 4,
            color: 2,
            key: "Am",
            date_added: "2024-03-05",
            year: 2003,
            play_count: 9,
            file_size: 9_830_400,
            bitrate: 320,
            track_number: 5,
            path: CRAZY,
            ..TestTrack::default()
        }]);
        let (doc, report) = Fixture::new().export(&lib, &no_timing);
        assert_eq!(report, NmlExportReport { tracks: 1, ..NmlExportReport::default() });
        let track = &doc.tracks[0];
        assert_eq!(track.location.volume, "D:");
        assert_eq!(track.location.volume_id, "1a2b3c4d");
        assert_eq!(track.location.dir, "/:Music/:DJ/:Live/:");
        assert_eq!(track.location.file, "Beyoncé & Jay-Z — \"Crazy\" <Live>.mp3");
        assert_eq!((track.title.as_str(), track.artist.as_str(), track.album.as_str()), ("Crazy", "Beyoncé & Jay-Z", "Live"));
        assert_eq!((track.genre.as_str(), track.label.as_str(), track.comment.as_str()), ("R&B", "Label", "two\nlines"));
        assert_eq!((track.remixer.as_str(), track.producer.as_str(), track.mix.as_str()), ("Remixer", "Writer", "Extended Mix"));
        assert_eq!((track.rating, track.colour, track.key, track.key_text.as_str()), (4, Some(1), Some(21), "Am"));
        assert_eq!(track.bpm, Some(128.5));
        assert_eq!((track.play_count, track.playtime_sec, track.release_year, track.track_number), (9, 240, 2003, 5));
        assert_eq!((track.import_date.as_str(), track.bitrate_bps, track.file_size_kib), ("2024/3/5", 320_000, 9_600));
        assert!(!track.lock, "no grid, nothing to lock");

        // The written file names the location with XML escaping only.
        let text = doc.to_nml(&stamp());
        assert!(text.contains(
            "<LOCATION DIR=\"/:Music/:DJ/:Live/:\" FILE=\"Beyoncé &amp; Jay-Z — &quot;Crazy&quot; &lt;Live>.mp3\" \
             VOLUME=\"D:\" VOLUMEID=\"1a2b3c4d\"></LOCATION>\n"
        ));
    }

    #[test]
    fn hot_cues_a_to_h_are_traktor_hot_cues_and_i_to_p_become_memory_cues() {
        let letters = ['A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J'];
        let cues: Vec<Cue> = letters.iter().zip(1u32..).map(|(&letter, n)| hot(letter, n * 1000)).collect();
        let lib = library_from(&[TestTrack { id: 1, title: "Ten", path: CRAZY, cues, ..TestTrack::default() }]);
        let (doc, report) = Fixture::new().export(&lib, &no_timing);
        assert_eq!(report.hot_cues_as_memory, 2);
        let slots: Vec<Option<u8>> = doc.tracks[0].cues.iter().map(|cue| cue.hotcue).collect();
        assert_eq!(slots, [Some(0), Some(1), Some(2), Some(3), Some(4), Some(5), Some(6), Some(7), None, None]);
        assert!(close(doc.tracks[0].cues[8].start_ms, 9000.0) && close(doc.tracks[0].cues[9].start_ms, 10_000.0));
        let text = doc.to_nml(&stamp());
        assert_eq!(text.matches("HOTCUE=\"-1\"").count(), 2);
        assert!(text.contains("HOTCUE=\"7\""));
    }

    #[test]
    fn loops_keep_their_length_and_slot() {
        let hot_loop = Cue { out_ms: 5000, ..hot('C', 3000) };
        let lib = library_from(&[TestTrack { id: 1, path: CRAZY, cues: vec![hot_loop, memory(8000, 8500)], ..TestTrack::default() }]);
        let (doc, _) = Fixture::new().export(&lib, &no_timing);
        let cues = &doc.tracks[0].cues;
        assert_eq!(cues.len(), 2);
        assert_eq!((cues[0].kind, cues[0].hotcue), (CueKind::Loop, Some(2)));
        assert!(close(cues[0].start_ms, 3000.0) && close(cues[0].len_ms, 2000.0));
        assert_eq!((cues[1].kind, cues[1].hotcue), (CueKind::Loop, None));
        assert!(close(cues[1].start_ms, 8000.0) && close(cues[1].len_ms, 500.0));
    }

    #[test]
    fn the_grid_and_cues_shift_by_the_files_offset() {
        let lib = library_from(&[TestTrack { id: 1, path: CRAZY, bpm_x100: 12_000, cues: vec![hot('A', 1000), memory(0, 0)], ..TestTrack::default() }]);
        let timing = |_: Row| TrackTiming { grid: vec![GridMarker { start_ms: 100.0, bpm: 128.0 }], offset_ms: 26.0 };
        let (doc, report) = Fixture::new().export(&lib, &timing);
        assert_eq!(report.with_grid, 1);
        let track = &doc.tracks[0];
        assert_eq!(track.grid, [GridMarker { start_ms: 126.0, bpm: 128.0 }]);
        assert_eq!(track.bpm, Some(128.0), "the grid's tempo wins over the stored one");
        assert!(track.lock);
        assert!(close(track.cues[0].start_ms, 1026.0) && close(track.cues[1].start_ms, 26.0));
        assert!(doc.to_nml(&stamp()).contains("TYPE=\"4\" START=\"126.000000\""));

        // A negative offset never puts a cue before the start.
        let early = |_: Row| TrackTiming { grid: Vec::new(), offset_ms: -26.0 };
        let (doc, _) = Fixture::new().export(&lib, &early);
        assert!(close(doc.tracks[0].cues[1].start_ms, 0.0));
        assert_eq!(doc.tracks[0].bpm, Some(120.0));
    }

    #[test]
    fn a_memory_cue_on_a_hot_cue_is_not_written_twice() {
        let cues = vec![hot('A', 1000), memory(1000, 0), memory(1001, 0), memory(1000, 3000), memory(1003, 0), hot('K', 1000)];
        let lib = library_from(&[TestTrack { id: 1, path: CRAZY, cues, ..TestTrack::default() }]);
        let (doc, report) = Fixture::new().export(&lib, &no_timing);
        let written = &doc.tracks[0].cues;
        let kinds: Vec<(Option<u8>, CueKind)> = written.iter().map(|cue| (cue.hotcue, cue.kind)).collect();
        assert_eq!(kinds, [(Some(0), CueKind::Cue), (None, CueKind::Loop), (None, CueKind::Cue)]);
        assert!(close(written[0].start_ms, 1000.0) && close(written[1].start_ms, 1000.0) && close(written[2].start_ms, 1003.0));
        assert_eq!(report.hot_cues_as_memory, 0, "K repeats A and is dropped");
    }

    #[test]
    fn intelligent_playlists_export_their_current_tracks() {
        let mut lib = library_from(&[
            TestTrack { id: 1, title: "One", path: "D:\\a\\one.mp3", genre: "House", ..TestTrack::default() },
            TestTrack { id: 2, title: "Two", path: "D:\\a\\two.mp3", genre: "Techno", ..TestTrack::default() },
            TestTrack { id: 3, title: "Three", path: "", genre: "House", ..TestTrack::default() },
        ]);
        let folder = add_folder(&mut lib, "Crates");
        let list = add_playlist(&mut lib, "Mixed", &[1, 0, 2]);
        let smart = add_smart_playlist(
            &mut lib,
            "House",
            r#"<NODE Id="1" LogicalOperator="1" AutomaticUpdate="0"><CONDITION PropertyName="genre" Operator="8" ValueUnit="" ValueLeft="House" ValueRight=""/></NODE>"#,
        );
        let mut playlists = (*lib.playlists()).clone();
        playlists.parent[list] = u32::try_from(folder).unwrap();
        lib.set_playlists(playlists);
        let (doc, report) = Fixture::new().export(&lib, &no_timing);
        assert_eq!(report.playlists, 2);
        let one = "D:/:a/:one.mp3".to_owned();
        let two = "D:/:a/:two.mp3".to_owned();
        assert_eq!(
            doc.playlists,
            [
                NmlNode::Folder {
                    name: "Crates".to_owned(),
                    children: vec![NmlNode::Playlist {
                        name: "Mixed".to_owned(),
                        uuid: format!("7262787472616b74{:016x}", 1000 + list),
                        keys: vec![two, one.clone()],
                    }],
                },
                NmlNode::Playlist { name: "House".to_owned(), uuid: format!("7262787472616b74{:016x}", 1000 + smart), keys: vec![one] },
            ]
        );
    }

    #[test]
    fn a_track_without_a_path_is_skipped_and_reported() {
        let lib = library_from(&[
            TestTrack { id: 1, title: "No Path", ..TestTrack::default() },
            TestTrack { id: 2, path: "\\\\nas\\music\\x.mp3", ..TestTrack::default() },
            TestTrack { id: 3, title: "Here", path: CRAZY, ..TestTrack::default() },
        ]);
        let (doc, report) = Fixture::new().export(&lib, &no_timing);
        assert_eq!(doc.tracks.len(), 1);
        assert_eq!(report.tracks, 1);
        assert_eq!(
            report.skipped,
            ["No Path: no file path".to_owned(), "Track 2: \\\\nas\\music\\x.mp3 is not a path on a local disk".to_owned()]
        );
    }

    #[test]
    fn cue_names_and_committed_keys_are_used() {
        let named = Cue { id: 41, ..hot('A', 1000) };
        let unnamed = Cue { id: 42, ..hot('B', 2000) };
        let lib = library_from(&[
            TestTrack { id: 1, path: CRAZY, key: "Am", cues: vec![named, unnamed], ..TestTrack::default() },
            TestTrack { id: 2, path: "D:\\b.mp3", key: "C", ..TestTrack::default() },
            TestTrack { id: 3, path: "D:\\c.mp3", key: "Am", ..TestTrack::default() },
        ]);
        let mut fixture = Fixture::new();
        fixture.cue_names.insert(41, "Drop".to_owned());
        fixture.keys.insert(1, "F#m".to_owned());
        fixture.keys.insert(3, String::new());
        let (doc, _) = fixture.export(&lib, &no_timing);
        let labels: Vec<&str> = doc.tracks[0].cues.iter().map(|cue| cue.name.as_str()).collect();
        assert_eq!(labels, ["Drop", ""]);
        assert_eq!((doc.tracks[0].key, doc.tracks[0].key_text.as_str()), (Some(18), "F#m"));
        assert_eq!((doc.tracks[1].key, doc.tracks[1].key_text.as_str()), (Some(0), "C"), "the index's key when none is committed");
        assert_eq!((doc.tracks[2].key, doc.tracks[2].key_text.as_str()), (None, ""), "a cleared committed key wins");
        let text = doc.to_nml(&stamp());
        assert!(text.contains("<CUE_V2 NAME=\"Drop\""));
        assert!(text.contains("<CUE_V2 NAME=\"n.n.\""));
    }
}
