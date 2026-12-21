//! All Duplicates: every group of tracks that share a title and an artist
//! and are less than three seconds apart in length, the best copy of each
//! group first, and which files of a group hold the same bytes.
//!
//! Read from the library index and one look at each listed file for its
//! size: no audio is decoded and nothing is written. The delete the screen
//! offers is in `delete_files.rs`.
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use rbl_index::Library;
use serde::Serialize;
use tauri::State;

use crate::commands::blocking;
use crate::error::AppResult;
use crate::state::AppState;

/// Two lengths this many whole seconds apart are two versions of a track,
/// an extended mix beside the original, not two copies of one.
const GAP_SEC: u32 = 3;

/// How much of each file one step of a comparison holds in memory.
const CHUNK: u64 = 1 << 20;

/// One copy in a group.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AllDuplicateTrackDto {
    pub id: String,
    /// The file a delete would act on.
    pub path: String,
    /// `MP3`, `M4A`, `FLAC`, `WAV` or `AIFF`; for a file type the library
    /// does not name, the file's extension in capitals, or nothing.
    pub format: String,
    /// `FLAC`, `WAV` or `AIFF`.
    pub lossless: bool,
    /// Bits; 0 when the library does not say.
    pub bit_depth: u16,
    /// Hz; 0 when the library does not say.
    pub sample_rate: u32,
    /// kbps; 0 when the library does not say.
    pub bitrate: u32,
    pub duration_sec: u32,
    /// As the library records it, not as the disk has it now.
    pub size_bytes: u64,
    /// Whether the file is on the disk as a regular file.
    pub present: bool,
    /// The first criterion of the quality order: the file is there, an
    /// `AIFF` or `WAV` is as large on the disk as its length says it must
    /// be, and the track is not shorter than the longest copy of its group
    /// of which both are true.
    pub complete: bool,
}

/// Tracks that are copies of one another, the best first.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AllDuplicateGroupDto {
    /// Of the first track, as displayed.
    pub title: String,
    pub artist: String,
    /// Always two or more.
    pub tracks: Vec<AllDuplicateTrackDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AllDuplicatesDto {
    /// The library generation the list was made from.
    pub generation: u32,
    /// Every group; there is no limit.
    pub groups: Vec<AllDuplicateGroupDto>,
}

/// The format's name, from rekordbox's own file type code and, for a code
/// that names none of the five, from the file's extension.
// ponytail: an M4A counts as lossy whatever is in it, because the code
// rekordbox writes is 4 for AAC and for ALAC alike. This app's own import
// writes 6 for a confirmed ALAC; read that code as lossless here if ALAC
// copies ever have to outrank an MP3 on more than their bit rate.
fn format_of(file_type: u8, path: &str) -> String {
    match file_type {
        1 => "MP3".to_owned(),
        4 => "M4A".to_owned(),
        5 => "FLAC".to_owned(),
        11 => "WAV".to_owned(),
        12 => "AIFF".to_owned(),
        _ => {
            let extension = Path::new(path).extension().and_then(std::ffi::OsStr::to_str).unwrap_or("").to_ascii_uppercase();
            if extension == "AIF" { "AIFF".to_owned() } else { extension }
        }
    }
}

fn is_uncompressed(format: &str) -> bool {
    matches!(format, "WAV" | "AIFF")
}

/// Whether an uncompressed file of `size` bytes is smaller than its length
/// says it must be: a copy that was cut off. The index has no channel
/// count, so that is the bit rate over the bit rate of one channel, and it
/// is believed only when the bit rate is within 2% of that many channels:
/// samples stored wider than their bit depth, 24 bits in 32, would give a
/// channel too many. Without a bit depth, a sample rate or a bit rate that
/// fits, nothing is said to be cut off.
///
/// The index holds whole seconds, so one second is taken off first, and 2%
/// is allowed below that: a file that is whole is never called cut off.
fn truncated(size: u64, seconds: u32, sample_rate: u32, bit_depth: u16, kbps: u32) -> bool {
    let channel_bits = u64::from(sample_rate) * u64::from(bit_depth);
    if channel_bits == 0 {
        return false;
    }
    let bit_rate = u64::from(kbps) * 1000;
    let channels = (bit_rate + channel_bits / 2) / channel_bits;
    // What that many channels are a second.
    let second_bits = channels * channel_bits;
    if second_bits == 0 || bit_rate.abs_diff(second_bits) * 50 > second_bits {
        return false;
    }
    let promised_bits = u128::from(seconds.saturating_sub(1)) * u128::from(second_bits);
    // `size < 0.98 * seconds * rate * channels * depth / 8`, in whole numbers.
    u128::from(size) * 8 * 100 < promised_bits * 98
}

/// The size of the regular file at `path`, or nothing when none is there.
fn file_len(path: &str) -> Option<u64> {
    let found = std::fs::metadata(path).ok()?;
    if found.is_file() {
        Some(found.len())
    } else {
        None
    }
}

/// The quality order, highest priority first. The greater value is the
/// better copy.
type Quality = (bool, bool, bool, u16, u32, bool, bool, u32, u64);

/// One copy of a group before its place in the order is known.
struct Listed {
    row: usize,
    /// An empty file, or an `AIFF` or `WAV` that is smaller than its length
    /// says it must be.
    cut_off: bool,
    /// As the screen gets it, but for `complete`: [`ranked`] sets that once
    /// it knows the length the group is held to.
    track: AllDuplicateTrackDto,
}

impl Listed {
    /// Not cut off and not over a second shorter than `longest`: what makes
    /// a copy complete when its file is there.
    fn whole(&self, longest: u32) -> bool {
        !self.cut_off && self.track.duration_sec.saturating_add(1) >= longest
    }
}

fn quality(copy: &Listed, longest: u32) -> Quality {
    let track = &copy.track;
    (
        // These two together are the first criterion, complete. They are
        // apart so that a copy whose file is gone never comes before one
        // whose file is there, or the screen would offer the only file left
        // for deletion, and so that copies whose files are all gone, on a
        // drive that is not connected, are still ordered by what the
        // library knows of them.
        track.present,
        copy.whole(longest),
        track.lossless,
        if track.lossless { track.bit_depth } else { 0 },
        if track.lossless { track.sample_rate } else { 0 },
        is_uncompressed(&track.format),
        track.format == "AIFF",
        if track.lossless { 0 } else { track.bitrate },
        track.size_bytes,
    )
}

/// One row before its group is ranked. `on_disk` gives the size of the
/// regular file at a path, or nothing when none is there.
fn listed(library: &Library, row: usize, on_disk: &impl Fn(&str) -> Option<u64>) -> Listed {
    let path = library.folder_path.get(row);
    let format = format_of(library.file_type.get(row).copied().unwrap_or(0), path);
    let bit_depth = library.bit_depth.get(row).copied().unwrap_or(0);
    let sample_rate = library.sample_rate.get(row).copied().unwrap_or(0);
    let bitrate = library.bitrate.get(row).copied().unwrap_or(0);
    let duration_sec = library.length_sec.get(row).copied().unwrap_or(0);
    let size_bytes = library.file_size.get(row).copied().unwrap_or(0);
    let file_size = if path.is_empty() { None } else { on_disk(path) };
    // The file itself says how large it is. The size the library recorded
    // only stands in for a file that is not there, and its 0 is a size the
    // library does not know, which says nothing.
    // A file without a byte in it holds no audio, whatever its format.
    let cut_off = file_size == Some(0)
        || (is_uncompressed(&format)
            && match file_size {
                Some(size) => truncated(size, duration_sec, sample_rate, bit_depth, bitrate),
                None => size_bytes != 0 && truncated(size_bytes, duration_sec, sample_rate, bit_depth, bitrate),
            });
    let lossless = is_uncompressed(&format) || format == "FLAC";
    Listed {
        row,
        cut_off,
        track: AllDuplicateTrackDto {
            // `groups` lets no row without an id in, so the 0 names no track.
            id: library.ids.get(row).copied().unwrap_or(0).to_string(),
            path: path.to_owned(),
            format,
            lossless,
            bit_depth,
            sample_rate,
            bitrate,
            duration_sec,
            size_bytes,
            present: file_size.is_some(),
            // Set by `ranked`.
            complete: false,
        },
    }
}

/// The length the copies of a group are held to: that of the longest copy
/// whose file is there and not cut off. A copy that was cut off keeps the
/// length it was imported with, and one whose file is gone may be of any
/// length, so neither may make a whole copy look short. Failing such a
/// copy it is the longest that is not cut off, and failing that the longest.
fn longest_sound(copies: &[Listed]) -> u32 {
    // No length here is 0, `groups` leaves those rows out, so a 0 below
    // says that there was no such copy.
    let (mut sound, mut intact, mut any) = (0_u32, 0_u32, 0_u32);
    for copy in copies {
        let length = copy.track.duration_sec;
        any = any.max(length);
        if !copy.cut_off {
            intact = intact.max(length);
            if copy.track.present {
                sound = sound.max(length);
            }
        }
    }
    if sound > 0 {
        sound
    } else if intact > 0 {
        intact
    } else {
        any
    }
}

/// One group as the screen lists it: the best copy first, and among copies
/// of one quality the library's upper row first.
fn ranked(library: &Library, mut rows: Vec<usize>, on_disk: &impl Fn(&str) -> Option<u64>) -> AllDuplicateGroupDto {
    // In row order first: the sort after it is stable.
    rows.sort_unstable();
    let mut copies: Vec<Listed> = rows.into_iter().map(|row| listed(library, row, on_disk)).collect();
    let longest = longest_sound(&copies);
    for copy in &mut copies {
        copy.track.complete = copy.track.present && copy.whole(longest);
    }
    copies.sort_by_key(|copy| std::cmp::Reverse(quality(copy, longest)));
    let best = copies.first().map_or(0, |copy| copy.row);
    AllDuplicateGroupDto {
        title: library.title.get(best).to_owned(),
        artist: library.artist_name(u32::try_from(best).unwrap_or(0)).to_owned(),
        tracks: copies.into_iter().map(|copy| copy.track).collect(),
    }
}

/// Every group of copies in the library.
///
/// Tracks are copies when they share a folded title and a folded artist, as
/// Find Duplicates folds them, and every two of them are less than
/// [`GAP_SEC`] seconds apart by length: a group is filled from its shortest
/// track up, and the first track too far from that one starts the next. A track without a title names nothing, a
/// length that is not known is not near any other, and a row without an id
/// cannot be named to the screen or to a delete, so all three are left out.
/// The groups come by title, artist and shortest length, so the list reads
/// the same from one look to the next. `on_disk` gives the size of the
/// regular file at a path, or nothing when none is there.
pub(crate) fn groups(library: &Library, on_disk: &impl Fn(&str) -> Option<u64>) -> Vec<AllDuplicateGroupDto> {
    let length = |row: usize| library.length_sec.get(row).copied().unwrap_or(0);
    let mut buckets: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    for row in 0..library.len() {
        let title = library.title_folded.get(row);
        // An id the loader could not read is 0 and names no track.
        if title.trim().is_empty() || length(row) == 0 || library.ids.get(row).copied().unwrap_or(0) == 0 {
            continue;
        }
        let artist = library.artists.folded(library.artist.get(row).copied().unwrap_or(rbl_index::NO_ID));
        buckets.entry((title, artist)).or_default().push(row);
    }
    let mut found: Vec<((&str, &str), Vec<usize>)> = Vec::new();
    for (key, mut rows) in buckets {
        rows.sort_by_key(|&row| length(row));
        let mut group: Vec<usize> = Vec::new();
        for row in rows {
            if group.first().is_some_and(|&shortest| length(row).abs_diff(length(shortest)) >= GAP_SEC) {
                found.push((key, std::mem::take(&mut group)));
            }
            group.push(row);
        }
        found.push((key, group));
    }
    found.retain(|(_, rows)| rows.len() > 1);
    found.sort_by(|(key, rows), (other_key, other_rows)| {
        let shortest = |group: &[usize]| group.first().map_or(0, |&row| length(row));
        key.cmp(other_key).then_with(|| shortest(rows).cmp(&shortest(other_rows)))
    });
    found.into_iter().map(|(_, rows)| ranked(library, rows, on_disk)).collect()
}

/// A track's file, as [`exact_copies`] found it on the disk.
struct OnDisk<'a> {
    id: &'a str,
    path: &'a Path,
    size: u64,
}

/// Whether two paths name one file: the same text, or two spellings that
/// open as the same file.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (rbl_core::durable::file_identity_at(a), rbl_core::durable::file_identity_at(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

/// Whether two files hold the same bytes, read a step at a time and no
/// further than the first step that differs. A file that cannot be read is
/// the same as no other.
fn same_bytes(a: &Path, b: &Path) -> bool {
    let (Ok(mut a), Ok(mut b)) = (std::fs::File::open(a), std::fs::File::open(b)) else {
        return false;
    };
    let (mut left, mut right) = (Vec::new(), Vec::new());
    loop {
        left.clear();
        right.clear();
        if a.by_ref().take(CHUNK).read_to_end(&mut left).is_err() || b.by_ref().take(CHUNK).read_to_end(&mut right).is_err() {
            return false;
        }
        if left != right {
            return false;
        }
        if left.is_empty() {
            return true;
        }
    }
}

/// Only files of one size are read, and one file under two tracks is
/// identical without a read.
fn identical(a: &OnDisk<'_>, b: &OnDisk<'_>) -> bool {
    a.size == b.size && (same_file(a.path, b.path) || same_bytes(a.path, b.path))
}

/// The sets of two or more among `tracks`, pairs of an id and its file,
/// whose files are identical byte for byte, each in the order given. A
/// track whose path is not absolute, whose file is not there or cannot be
/// read is in no set, and an id named twice is one track.
pub(crate) fn exact_copies(tracks: &[(String, String)]) -> Vec<Vec<String>> {
    let mut seen = HashSet::new();
    let files: Vec<OnDisk<'_>> = tracks
        .iter()
        .filter_map(|(id, path)| {
            let path = Path::new(path);
            if !path.is_absolute() || !seen.insert(id.as_str()) {
                return None;
            }
            let found = std::fs::metadata(path).ok()?;
            if !found.is_file() {
                return None;
            }
            Some(OnDisk { id: id.as_str(), path, size: found.len() })
        })
        .collect();
    // Identical is transitive, so the first file of a set speaks for it.
    let mut sets: Vec<Vec<&OnDisk<'_>>> = Vec::new();
    for file in &files {
        if let Some(set) = sets.iter_mut().find(|set| set.first().is_some_and(|first| identical(first, file))) {
            set.push(file);
        } else {
            sets.push(vec![file]);
        }
    }
    sets.into_iter()
        .filter(|set| set.len() > 1)
        .map(|set| set.into_iter().map(|file| file.id.to_owned()).collect())
        .collect()
}

/// All Duplicates: every group of copies in the collection, the best copy
/// of each first ([`groups`]). One look at the disk per listed track says
/// whether its file is there and how large it is.
#[tauri::command]
pub async fn all_duplicates(state: State<'_, Arc<AppState>>) -> AppResult<AllDuplicatesDto> {
    // The generation before the library: read the other way round, a list
    // made from the older library could carry the newer number, and the
    // screen would take it for current.
    let generation = state.summary().3;
    let library = state.library()?;
    blocking("all_duplicates", move || Ok(AllDuplicatesDto { generation, groups: groups(&library, &file_len) })).await
}

/// Which of one group's tracks are exact copies ([`exact_copies`]). Asked
/// per group and only when the screen needs it: it reads the files. A track
/// that is no longer in the library is in no set; nothing here is an error.
#[tauri::command]
pub async fn duplicate_exact_copies(state: State<'_, Arc<AppState>>, tracks: Vec<String>) -> AppResult<Vec<Vec<String>>> {
    let library = state.library()?;
    blocking("duplicate_exact_copies", move || {
        let files: Vec<(String, String)> = tracks
            .into_iter()
            .filter_map(|id| {
                let row = library.row_of(&id)? as usize;
                Some((id, library.folder_path.get(row).to_owned()))
            })
            .collect();
        Ok(exact_copies(&files))
    })
    .await
}

#[cfg(test)]
#[allow(clippy::pedantic, clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use rbl_index::testing::{library_from, TestTrack};
    use tauri::Manager;

    const MP3: u8 = 1;
    const FLAC: u8 = 5;
    const WAV: u8 = 11;
    const AIFF: u8 = 12;

    /// A track of the one synthetic artist.
    fn copy(id: u64, title: &'static str, length_sec: u32) -> TestTrack {
        TestTrack { id, title, artist: "Test Artist", length_sec, path: "/music/copy.mp3", ..TestTrack::default() }
    }

    /// A five-minute track with what the quality order reads.
    fn audio(id: u64, title: &'static str, file_type: u8, bit_depth: u16, sample_rate: u32, bitrate: u32, file_size: u64) -> TestTrack {
        TestTrack { file_type, bit_depth, sample_rate, bitrate, file_size, ..copy(id, title, 300) }
    }

    /// Every file is there and none is cut off.
    fn there(_: &str) -> Option<u64> {
        Some(u64::MAX)
    }

    /// The ids of every group, in the order the screen lists them.
    fn ids(groups: &[AllDuplicateGroupDto]) -> Vec<Vec<&str>> {
        groups.iter().map(|group| group.tracks.iter().map(|track| track.id.as_str()).collect()).collect()
    }

    #[test]
    fn copies_share_a_title_and_an_artist_and_are_less_than_three_seconds_apart() {
        let library = library_from(&[
            copy(1, "Night Drive", 300),
            // The extended version: the same title, two minutes longer.
            copy(2, "Night Drive", 420),
            // Two seconds from the first: a copy.
            copy(3, "Night Drive", 302),
            // Two from that one but four from the first: no copy of both, so
            // it is apart, and alone.
            copy(4, "Night Drive", 304),
            // Three seconds after the last of those: apart, and alone.
            copy(5, "Night Drive", 307),
            // A length that is not known and a blank title are left out.
            copy(6, "Night Drive", 0),
            copy(7, " ", 300),
            copy(8, " ", 300),
            // Case aside, as Find Duplicates folds it: a copy of track 2.
            copy(9, "NIGHT DRIVE", 421),
            // Another artist and another title are copies of nothing.
            TestTrack { artist: "Someone Else", ..copy(10, "Night Drive", 300) },
            copy(11, "Other Title", 300),
        ]);
        let found = groups(&library, &there);
        // By title and then the shortest length. In the first group only the
        // longest is complete.
        assert_eq!(ids(&found), [vec!["3", "1"], vec!["2", "9"]]);
        assert_eq!((found[0].title.as_str(), found[0].artist.as_str()), ("Night Drive", "Test Artist"));
        let complete: Vec<bool> = found[0].tracks.iter().map(|track| track.complete).collect();
        assert_eq!(complete, [true, false], "a track over a second shorter than the longest is not complete");
        assert!(found[1].tracks.iter().all(|track| track.complete), "one second short is within the tolerance");
    }

    #[test]
    fn each_criterion_of_the_quality_order_decides_in_its_turn() {
        // Per title the lesser copy is the upper row and the better one on
        // what the order reads next, so neither the row order nor a later
        // criterion can stand in for the one that is meant to decide.
        let library = library_from(&[
            // 1, complete: a lossless copy two seconds short, a whole MP3.
            TestTrack { length_sec: 298, ..audio(10, "Complete", FLAC, 24, 96_000, 0, 90_000_000) },
            audio(11, "Complete", MP3, 16, 44_100, 320, 12_000_000),
            // 2, lossless.
            audio(20, "Lossless", MP3, 16, 44_100, 320, 40_000_000),
            audio(21, "Lossless", FLAC, 16, 44_100, 0, 30_000_000),
            // 3, bit depth, before the sample rate.
            audio(30, "Bit Depth", FLAC, 16, 96_000, 0, 60_000_000),
            audio(31, "Bit Depth", FLAC, 24, 44_100, 0, 50_000_000),
            // 4, sample rate, before uncompressed.
            audio(40, "Sample Rate", WAV, 16, 44_100, 0, 60_000_000),
            audio(41, "Sample Rate", FLAC, 16, 96_000, 0, 50_000_000),
            // 5, uncompressed.
            audio(50, "Uncompressed", FLAC, 16, 44_100, 0, 60_000_000),
            audio(51, "Uncompressed", WAV, 16, 44_100, 0, 53_000_000),
            // 6, AIFF above WAV.
            audio(60, "Aiff", WAV, 16, 44_100, 0, 60_000_000),
            audio(61, "Aiff", AIFF, 16, 44_100, 0, 53_000_000),
            // 7, bit rate; a lossy file's bit depth and sample rate say nothing.
            audio(70, "Bit Rate", MP3, 24, 48_000, 192, 13_000_000),
            audio(71, "Bit Rate", MP3, 16, 44_100, 320, 12_000_000),
            // 8, file size.
            audio(80, "Size", MP3, 16, 44_100, 320, 11_000_000),
            audio(81, "Size", MP3, 16, 44_100, 320, 12_000_000),
        ]);
        let found = groups(&library, &there);
        let mut order = ids(&found);
        order.sort_unstable();
        assert_eq!(
            order,
            [["11", "10"], ["21", "20"], ["31", "30"], ["41", "40"], ["51", "50"], ["61", "60"], ["71", "70"], ["81", "80"]]
        );
    }

    #[test]
    fn a_cut_off_aiff_loses_to_a_complete_mp3_and_a_whole_one_does_not() {
        // 16 bit, 44.1 kHz, stereo: 176,400 bytes a second, 52,920,000 in
        // five minutes.
        fn on_disk(path: &str) -> Option<u64> {
            Some(match path {
                "/music/cut.aiff" => 10_000_000,
                // Half a second under the 300 the library rounds to: whole.
                "/music/whole.aiff" => 299 * 176_400 + 88_200,
                _ => 52_920_000,
            })
        }
        let library = library_from(&[
            // Cut off after it was imported: the library still has the size
            // of the whole file, and only the file says otherwise.
            TestTrack { path: "/music/cut.aiff", ..audio(1, "Cut Off", AIFF, 16, 44_100, 1411, 52_920_000) },
            audio(2, "Cut Off", MP3, 16, 44_100, 320, 12_000_000),
            TestTrack { path: "/music/whole.aiff", ..audio(3, "Whole", AIFF, 16, 44_100, 1411, 52_920_000) },
            audio(4, "Whole", MP3, 16, 44_100, 320, 12_000_000),
            // The library does not know the size: the file says it is whole.
            TestTrack { path: "/music/no-size.wav", ..audio(5, "No Size", WAV, 16, 44_100, 1411, 0) },
            audio(6, "No Size", MP3, 16, 44_100, 320, 12_000_000),
        ]);
        let found = groups(&library, &on_disk);
        assert_eq!(ids(&found), [vec!["2", "1"], vec!["5", "6"], vec!["3", "4"]]);
        let cut_off = &found[0].tracks[1];
        assert!(cut_off.present && !cut_off.complete && cut_off.lossless && cut_off.format == "AIFF");
        assert_eq!(cut_off.size_bytes, 52_920_000, "the size the screen gets is the library's");
        assert!(found[1].tracks.iter().chain(&found[2].tracks).all(|track| track.complete));
        // Without a bit depth, a sample rate or a bit rate nothing says how
        // large the file must be.
        assert!(!truncated(1, 300, 44_100, 0, 1411) && !truncated(1, 300, 0, 16, 1411) && !truncated(1, 300, 44_100, 16, 0));
        // 24 bits stored in 32 have the bit rate of 2.67 channels of 24
        // bits: three is not believed, where two channels of 24 bits are.
        assert!(truncated(1, 300, 44_100, 24, 2117) && !truncated(1, 300, 44_100, 24, 2822));
        // A file type the library does not name is read from the extension.
        assert_eq!([format_of(0, "/music/a.aif"), format_of(0, "/music/a.ogg"), format_of(0, "streaming:track")], ["AIFF", "OGG", ""]);
    }

    #[test]
    fn an_empty_file_never_comes_before_one_that_holds_audio() {
        fn on_disk(path: &str) -> Option<u64> {
            Some(if path == "/music/empty.flac" { 0 } else { 12_000_000 })
        }
        let library = library_from(&[
            // Better by every other criterion, and the library still has the
            // size it was imported with.
            TestTrack { path: "/music/empty.flac", ..audio(1, "Empty", FLAC, 24, 96_000, 0, 90_000_000) },
            audio(2, "Empty", MP3, 16, 44_100, 128, 5_000_000),
        ]);
        let found = groups(&library, &on_disk);
        assert_eq!(ids(&found), [vec!["2", "1"]]);
        assert!(found[0].tracks[0].complete && !found[0].tracks[1].complete);
    }

    #[test]
    fn a_copy_that_is_cut_off_or_gone_does_not_make_a_whole_copy_look_short() {
        fn on_disk(path: &str) -> Option<u64> {
            match path {
                "/music/cut.aiff" => Some(10_000_000),
                "/music/gone.flac" | "/music/gone.aiff" | "/music/gone.mp3" | "/music/gone.wav" => None,
                _ => Some(52_920_000),
            }
        }
        /// An AIFF that was cut off after it was imported: the library has
        /// the length of the whole file, two seconds more than the MP3.
        fn cut(id: u64, title: &'static str) -> TestTrack {
            TestTrack { path: "/music/cut.aiff", length_sec: 302, ..audio(id, title, AIFF, 16, 44_100, 1411, 53_272_800) }
        }
        let library = library_from(&[
            cut(1, "Longer"),
            audio(2, "Longer", MP3, 16, 44_100, 320, 12_000_000),
            // The same beside a copy that is longer still, whose file is gone.
            cut(3, "Longest Gone"),
            TestTrack { length_sec: 301, ..audio(4, "Longest Gone", MP3, 16, 44_100, 320, 12_000_000) },
            TestTrack { path: "/music/gone.flac", length_sec: 303, ..audio(5, "Longest Gone", FLAC, 16, 44_100, 0, 30_000_000) },
            // No file is there, as on a drive that is not connected: the
            // size the library recorded says which copy was cut off, and a
            // size it does not know says nothing.
            TestTrack { path: "/music/gone.aiff", length_sec: 302, ..audio(6, "Unplugged", AIFF, 16, 44_100, 1411, 10_000_000) },
            TestTrack { path: "/music/gone.mp3", ..audio(7, "Unplugged", MP3, 16, 44_100, 320, 12_000_000) },
            TestTrack { path: "/music/gone.wav", ..audio(8, "Unplugged", WAV, 16, 44_100, 1411, 0) },
        ]);
        let found = groups(&library, &on_disk);
        assert_eq!(ids(&found), [vec!["2", "1"], vec!["4", "3", "5"], vec!["8", "7", "6"]]);
        assert!(found[0].tracks[0].complete && found[1].tracks[0].complete, "the whole MP3 is held to its own length");
        assert!(!found[0].tracks[1].complete && !found[1].tracks[1].complete);
        assert!(found[2].tracks.iter().all(|track| !track.present && !track.complete));
    }

    #[test]
    fn a_copy_whose_file_is_gone_never_comes_before_one_that_is_there() {
        fn on_disk(path: &str) -> Option<u64> {
            if path.contains("gone") {
                None
            } else {
                Some(u64::MAX)
            }
        }
        let library = library_from(&[
            // No file of this group is there: still listed, by the order alone.
            TestTrack { path: "/music/gone.mp3", ..audio(1, "All Gone", MP3, 16, 44_100, 128, 5_000_000) },
            TestTrack { path: "/music/gone.flac", ..audio(2, "All Gone", FLAC, 16, 44_100, 0, 30_000_000) },
            // The better file by every criterion, and the longer one; but
            // it is not on the disk, so the MP3 is not held to its length.
            TestTrack { path: "/music/gone.flac", length_sec: 302, ..audio(3, "Gone", FLAC, 24, 96_000, 0, 90_000_000) },
            audio(4, "Gone", MP3, 16, 44_100, 128, 5_000_000),
            // A track without a path has no file either.
            TestTrack { path: "", ..audio(5, "No Path", FLAC, 24, 96_000, 0, 90_000_000) },
            audio(6, "No Path", MP3, 16, 44_100, 128, 5_000_000),
        ]);
        let found = groups(&library, &on_disk);
        assert_eq!(ids(&found), [vec!["2", "1"], vec!["4", "3"], vec!["6", "5"]]);
        let on_the_disk: Vec<(bool, bool)> = found[1].tracks.iter().map(|track| (track.present, track.complete)).collect();
        assert_eq!(on_the_disk, [(true, true), (false, false)]);
        assert!(found[2].tracks[0].complete && !found[2].tracks[1].present);
    }

    #[test]
    fn a_row_without_an_id_is_in_no_group() {
        let mut library = library_from(&[copy(1, "Night Drive", 300), copy(2, "Night Drive", 300)]);
        assert_eq!(ids(&groups(&library, &there)), [vec!["1", "2"]]);
        library.ids[1] = 0;
        assert!(groups(&library, &there).is_empty(), "an id that could not be read names no track");
        library.ids.truncate(1);
        assert!(groups(&library, &there).is_empty());
    }

    #[test]
    fn copies_of_one_quality_stay_in_the_row_order_of_the_library() {
        let library = library_from(&[
            audio(7, "Tie", MP3, 16, 44_100, 320, 12_000_000),
            audio(3, "Tie", MP3, 16, 44_100, 320, 12_000_000),
            audio(5, "Tie", MP3, 16, 44_100, 320, 12_000_000),
        ]);
        assert_eq!(ids(&groups(&library, &there)), [vec!["7", "3", "5"]]);
    }

    #[test]
    fn exact_copies_are_files_of_one_size_with_the_same_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path.to_string_lossy().into_owned()
        };
        // Longer than one step of the comparison, and unlike in the last byte only.
        let long = vec![7_u8; usize::try_from(CHUNK).unwrap() + 5];
        let mut all_but_the_last = long.clone();
        *all_but_the_last.last_mut().unwrap() = 8;
        let one_file = file("one-file.wav", b"under two tracks");
        let first = file("first.wav", b"the same bytes");
        let tracks: Vec<(String, String)> = [
            ("1", first.clone()),
            // The same size, other bytes.
            ("2", file("other.wav", b"not the same!!")),
            ("3", file("copy.wav", b"the same bytes")),
            // The same start, another size.
            ("4", file("longer.wav", b"the same bytes and more")),
            ("5", one_file.clone()),
            ("6", one_file),
            ("7", dir.path().join("missing.wav").to_string_lossy().into_owned()),
            ("8", "relative.wav".to_owned()),
            ("9", file("long.wav", &long)),
            ("10", file("long-but-one.wav", &all_but_the_last)),
            ("11", file("long-copy.wav", &long)),
            // An id named twice is one track, not a copy of itself.
            ("1", first),
            // A folder is no file.
            ("12", dir.path().to_string_lossy().into_owned()),
        ]
        .into_iter()
        .map(|(id, path)| (id.to_owned(), path))
        .collect();
        assert_eq!(exact_copies(&tracks), [vec!["1", "3"], vec!["5", "6"], vec!["9", "11"]]);
        assert!(exact_copies(&[]).is_empty());
    }

    #[test]
    fn the_commands_read_the_loaded_library() {
        let dir = tempfile::tempdir().unwrap();
        let location = rbl_db::fixture::build(dir.path(), rbl_db::fixture::Shape {
            tracks: 3, playlists: 0, history_sessions: 0, ..Default::default()
        }).unwrap();
        let file = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, b"audio").unwrap();
            path.to_string_lossy().into_owned()
        };
        let files = [file("first.mp3"), file("second.mp3")];
        let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadWrite).unwrap();
        // Tracks 0 and 1 get one title and a file each; track 2 keeps its own.
        for (index, path) in files.iter().enumerate() {
            db.connection()
                .execute(
                    "UPDATE djmdContent SET Title = 'Same Song', FolderPath = ?1 WHERE ID = ?2",
                    rusqlite::params![path, rbl_db::fixture::track_id(index)],
                )
                .unwrap();
        }
        let (library, _) = rbl_index::load(&db).unwrap();
        let state = Arc::new(AppState::with_backups(dir.path().join("backups")));
        state.set_library(library, false, db.schema().db_version, 0, location);
        drop(db);
        let app = tauri::test::mock_app();
        app.manage(Arc::clone(&state));
        let id = rbl_db::fixture::track_id;

        let found = tauri::async_runtime::block_on(all_duplicates(app.state())).unwrap();
        assert_eq!(found.generation, state.summary().3);
        assert_eq!(found.groups.len(), 1, "track 2 has a title of its own");
        let mut listed = ids(&found.groups).concat();
        listed.sort_unstable();
        assert_eq!(listed, [id(0), id(1)]);
        let group = &found.groups[0];
        assert_eq!(group.title, "Same Song");
        assert!(group.tracks.iter().all(|track| track.present && track.complete && track.format == "MP3" && !track.lossless));
        assert!(group.tracks.iter().all(|track| files.contains(&track.path)), "the path is the file's own");
        let wire = serde_json::to_value(&group.tracks[0]).unwrap();
        for key in ["id", "path", "format", "lossless", "bitDepth", "sampleRate", "bitrate", "durationSec", "sizeBytes", "present", "complete"] {
            assert!(wire.get(key).is_some(), "the wire shape has no {key}");
        }

        // In the order given, and an id that names no track is in no set.
        let copies = tauri::async_runtime::block_on(duplicate_exact_copies(
            app.state(), vec![id(1), "999999".to_owned(), id(0), id(2)],
        )).unwrap();
        assert_eq!(copies, [vec![id(1), id(0)]]);
    }
}
