//! What a Traktor export reads from the library beyond the index: each
//! track's beat grid from its analysis file, the Traktor offset of its audio,
//! and the names of its cues.
//!
//! A rekordbox grid is a list of beats; Traktor's is a list of markers, each
//! a downbeat and the tempo from there on. One marker per run of constant
//! tempo turns the first into the second. A dynamic analysis can change tempo
//! on almost every beat; past [`MAX_GRID_MARKERS`] runs the grid is written
//! as one marker at its average tempo instead.

use std::collections::HashMap;
use std::path::Path;

use rbl_anlz::{Anlz, Beat};
use rbl_core::nml::{GridMarker, TrackTiming, MAX_GRID_MARKERS};
use rusqlite::types::ValueRef;

/// One marker per constant-tempo run: on the run's first downbeat
/// (`beat_number` 1, else its first beat), at `60000·(n−1)/(t_last−t_first)`
/// BPM over the run's `n` beats when it has two or more, else its stored
/// tempo. More than [`MAX_GRID_MARKERS`] runs give one marker on the first
/// downbeat at the whole grid's tempo. No beats, no markers.
pub fn grid_markers(beats: &[Beat]) -> Vec<GridMarker> {
    let runs: Vec<&[Beat]> = beats.chunk_by(|a, b| a.tempo_x100 == b.tempo_x100).collect();
    if runs.len() > MAX_GRID_MARKERS {
        return marker(beats).into_iter().collect();
    }
    runs.into_iter().filter_map(marker).collect()
}

/// A track's grid from its `.DAT` (with the grid offset rekordbox keeps in
/// the file applied) and, when `is_mp3`, the Traktor offset of its audio.
/// Anything that cannot be read gives no grid or 0.0: an export must not stop
/// on one bad file.
pub fn read_timing(share_root: &Path, analysis_path: &str, audio_path: &Path, is_mp3: bool) -> TrackTiming {
    let grid = rbl_anlz::resolve(share_root, analysis_path)
        .and_then(|dat| Anlz::read(&dat))
        .ok()
        .map_or_else(Vec::new, |anlz| grid_markers(&shifted_beats(&anlz)));
    let offset_ms = if is_mp3 { rbl_core::mpeg::traktor_offset_ms_at(audio_path) } else { 0.0 };
    TrackTiming { grid, offset_ms }
}

/// The non-empty `djmdCue.Comment` of every live cue, by numeric cue id.
pub fn cue_names(conn: &rusqlite::Connection) -> crate::Result<HashMap<u32, String>> {
    let mut statement = conn.prepare(
        "SELECT ID, Comment FROM djmdCue WHERE rb_local_deleted = 0 AND Comment IS NOT NULL AND Comment <> ''",
    )?;
    let mut rows = statement.query([])?;
    let mut names = HashMap::new();
    while let Some(row) = rows.next()? {
        let Ok(id) = text(row.get_ref(0)?).trim().parse::<u32>() else { continue };
        let name = text(row.get_ref(1)?);
        if !name.trim().is_empty() {
            names.insert(id, name);
        }
    }
    Ok(names)
}

/// The marker for one run of beats; `None` for no beats or no tempo.
fn marker(run: &[Beat]) -> Option<GridMarker> {
    let first = run.first()?;
    let last = run.last()?;
    let anchor = run.iter().find(|beat| beat.beat_number == 1).unwrap_or(first);
    let intervals = u32::try_from(run.len() - 1).unwrap_or(u32::MAX);
    let span = last.time_ms.saturating_sub(first.time_ms);
    let bpm = if intervals > 0 && span > 0 {
        60_000.0 * f64::from(intervals) / f64::from(span)
    } else {
        f64::from(first.tempo_x100) / 100.0
    };
    (bpm.is_finite() && bpm > 0.0).then_some(GridMarker { start_ms: f64::from(anchor.time_ms), bpm })
}

/// The file's beats moved by its grid offset, as the app draws them.
fn shifted_beats(anlz: &Anlz) -> Vec<Beat> {
    let offset = i64::from(anlz.grid_offset().unwrap_or(0));
    anlz.beat_grid()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|beat| u32::try_from(i64::from(beat.time_ms) + offset).ok().map(|time_ms| Beat { time_ms, ..beat }))
        .collect()
}

/// A column as text, whatever SQLite stored it as.
fn text(value: ValueRef<'_>) -> String {
    match value {
        ValueRef::Null => String::new(),
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        ValueRef::Integer(number) => number.to_string(),
        ValueRef::Real(number) => number.to_string(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// `count` beats from `start_ms` at `tempo_x100`, numbered from
    /// `first_number`, each time rounded down to the millisecond as the file holds it.
    fn beats(start_ms: u32, tempo_x100: u16, count: u32, first_number: u16) -> Vec<Beat> {
        (0..count)
            .map(|index| Beat {
                beat_number: u16::try_from((u32::from(first_number) - 1 + index) % 4 + 1).unwrap(),
                tempo_x100,
                time_ms: start_ms + u32::try_from(u64::from(index) * 6_000_000 / u64::from(tempo_x100)).unwrap(),
            })
            .collect()
    }

    fn near(value: f64, expected: f64, within: f64) -> bool {
        (value - expected).abs() < within
    }

    #[test]
    fn a_constant_grid_becomes_one_marker_on_the_first_downbeat() {
        // The first beat is beat 3 of its bar: the marker goes two beats in.
        let markers = grid_markers(&beats(100, 12_800, 400, 3));
        assert_eq!(markers.len(), 1);
        assert!(near(markers[0].start_ms, 1037.0, 1e-9), "{markers:?}");
        assert!(near(markers[0].bpm, 128.0, 0.01), "{markers:?}");
        let none = grid_markers(&[]);
        assert!(none.is_empty(), "no beats, no markers: {none:?}");
        // A single beat keeps its stored tempo.
        let single = grid_markers(&beats(0, 12_400, 1, 1));
        assert_eq!(single, [GridMarker { start_ms: 0.0, bpm: 124.0 }]);
    }

    #[test]
    fn a_tempo_change_starts_a_new_marker() {
        let mut grid = beats(0, 12_000, 64, 1);
        grid.extend(beats(32_000, 13_000, 64, 1));
        let markers = grid_markers(&grid);
        assert_eq!(markers.len(), 2, "{markers:?}");
        assert!(near(markers[0].start_ms, 0.0, 1e-9) && near(markers[0].bpm, 120.0, 0.01), "{markers:?}");
        assert!(near(markers[1].start_ms, 32_000.0, 1e-9) && near(markers[1].bpm, 130.0, 0.01), "{markers:?}");
    }

    #[test]
    fn a_noisy_dynamic_grid_collapses_to_one_marker() {
        // The stored tempo wobbles by 0.01 BPM on every beat: 40 runs.
        let grid: Vec<Beat> = beats(250, 12_800, 40, 2)
            .into_iter()
            .enumerate()
            .map(|(index, beat)| Beat { tempo_x100: if index % 2 == 0 { 12_800 } else { 12_801 }, ..beat })
            .collect();
        let markers = grid_markers(&grid);
        assert_eq!(markers.len(), 1, "{markers:?}");
        // Beat 2 first, so the downbeat is three beats in.
        assert!(near(markers[0].start_ms, 250.0 + 1406.0, 1e-9), "{markers:?}");
        assert!(near(markers[0].bpm, 128.0, 0.05), "{markers:?}");
    }

    #[test]
    fn an_unreadable_analysis_file_gives_no_grid() {
        let dir = tempfile::tempdir().unwrap();
        let share = dir.path().join("share");
        let bad = share.join("PIONEER/USBANLZ/ab/ANLZ0000.DAT");
        std::fs::create_dir_all(bad.parent().unwrap()).unwrap();
        std::fs::write(&bad, b"not an analysis file").unwrap();
        let audio = dir.path().join("missing.mp3");
        for analysis in ["/PIONEER/USBANLZ/ab/ANLZ0000.DAT", "/PIONEER/USBANLZ/cd/ANLZ0000.DAT", "", "/../outside.DAT"] {
            assert_eq!(read_timing(&share, analysis, &audio, true), TrackTiming::default(), "{analysis}");
        }
    }

    #[test]
    fn the_grid_is_read_from_the_analysis_file_with_its_offset() {
        let dir = tempfile::tempdir().unwrap();
        let share = dir.path().join("share");
        let dat = share.join("PIONEER/USBANLZ/ab/ANLZ0000.DAT");
        std::fs::create_dir_all(dat.parent().unwrap()).unwrap();
        let mut builder = rbl_anlz::AnlzBuilder::new();
        builder.beat_grid(&beats(100, 12_800, 400, 3));
        let shifted = rbl_anlz::parse(&builder.finish()).unwrap().with_grid_offset(10).unwrap();
        std::fs::write(&dat, shifted).unwrap();
        let timing = read_timing(&share, "/PIONEER/USBANLZ/ab/ANLZ0000.DAT", &dir.path().join("a.wav"), false);
        assert_eq!(timing.grid.len(), 1, "{timing:?}");
        assert!(near(timing.grid[0].start_ms, 1047.0, 1e-9), "{timing:?}");
        assert!(near(timing.offset_ms, 0.0, 1e-9));
    }

    #[test]
    fn cue_names_are_read_for_named_cues_only() {
        use crate::fixture::{self, track_id, Shape};
        use crate::write::Writer;

        let dir = tempfile::tempdir().unwrap();
        let location = fixture::build(dir.path(), Shape { tracks: 4, playlists: 1, tracks_per_playlist: 4, history_sessions: 0, ..Shape::default() }).unwrap();
        let mut writer = Writer::open(location, dir.path().join("backups")).unwrap();
        writer.disable_automatic_backups();
        let named = writer.add_cue(&track_id(1), 1, 1000).unwrap();
        let unnamed = writer.add_cue(&track_id(1), 0, 2000).unwrap();
        let blank = writer.add_cue(&track_id(1), 0, 3000).unwrap();
        writer.set_cue_comment(&named, "Drop").unwrap();
        writer.set_cue_comment(&blank, "   ").unwrap();

        let stored = cue_names(writer.library().connection()).unwrap();
        assert_eq!(stored.get(&named.parse::<u32>().unwrap()).map(String::as_str), Some("Drop"));
        assert!(!stored.contains_key(&unnamed.parse::<u32>().unwrap()));
        assert!(!stored.contains_key(&blank.parse::<u32>().unwrap()));
    }
}
