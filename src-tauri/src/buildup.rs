//! The length of each track's build-up, for the browser's Preview column:
//! read from the analysis files and kept on disk between runs.
//!
//! The rule is [`rbl_index::buildup`]. This module gives it what it reads, a
//! track's colour overview and colour detail ([`read_overview`]) and its
//! tempo, and keeps what it found in a file of the app's own ([`Store`]), so
//! only the first sort ever reads every analysis file.
//!
//! The file is a cache and nothing else: every outcome in it can be read
//! again from the analysis files, so a file that is missing, damaged or
//! from another version is never an error. It reads as empty and the next
//! sort writes a new one.

use std::collections::HashMap;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use parking_lot::Mutex;
use rbl_index::Buildup;
use serde::{Deserialize, Serialize};

/// The store's file name.
pub const FILE: &str = "buildup.json";

/// What the file holds outcomes of: this format, read by this rule. A file
/// with another number is ignored, so raise it whenever
/// [`Buildup::with_beat`] or one of its constants changes, or the outcomes
/// kept from before would outlive the change. Version 1 was the bass of the
/// three-band overview, version 2 the build-up in seconds, version 3 the
/// overview-only share.
const VERSION: u32 = 4;

/// The waveforms the rule reads, both in the `.EXT`: the 1,200-column colour
/// overview (`PWV4`), six bytes a column: height, two unused, red, green,
/// blue;
const OVERVIEW: &str = "colour";
/// and the colour detail (`PWV5`), two bytes an entry, 150 entries a second.
const DETAIL: &str = "colourDetail";

/// The longest overview that is read. A real one is 7,200 bytes; a section
/// that claims more than this is not one.
const MAX_OVERVIEW_BYTES: u64 = 1 << 20;
/// The longest detail that is read: 300 bytes a second, so this is over
/// seven hours; a section that claims more is not one.
const MAX_DETAIL_BYTES: u64 = 8 << 20;

/// Where the installed app keeps the store: its own data folder, beside the
/// Last played log and by the same rule ([`crate::last_played::default_path`]),
/// so a run that names its own state folder never reads or writes the
/// installed app's file.
pub fn default_path() -> PathBuf {
    crate::last_played::default_path().with_file_name(FILE)
}

/// The file that holds the overview of the analysis whose share-relative
/// `.DAT` is `relative`, or `None` for a path that escapes the share root.
/// Only the path; nothing is read here.
pub(crate) fn overview_file(share: &Path, relative: &str) -> Option<PathBuf> {
    let dat = rbl_anlz::resolve(share, relative).ok()?;
    let (sibling, ..) = crate::commands::waveform_layout(OVERVIEW);
    Some(sibling.map_or_else(|| dat.clone(), |ext| rbl_anlz::sibling(&dat, ext)))
}

/// The next twelve bytes of `file`: a section's tag and its two lengths.
/// `None` at the end of the file.
fn frame(file: &mut std::fs::File) -> std::io::Result<Option<[u8; rbl_anlz::SECTION_FRAME]>> {
    let mut frame = [0_u8; rbl_anlz::SECTION_FRAME];
    match file.read_exact(&mut frame) {
        Ok(()) => Ok(Some(frame)),
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(None),
        Err(e) => Err(e),
    }
}

/// The big-endian length at byte `at` of a frame, 0 past its end.
fn word(frame: &[u8], at: usize) -> u64 {
    let bytes = frame.get(at..at + 4).and_then(|bytes| <[u8; 4]>::try_from(bytes).ok());
    bytes.map_or(0, |bytes| u64::from(u32::from_be_bytes(bytes)))
}

/// The waveforms the rule reads from one analysis file, each empty when the
/// file does not hold a whole one.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Waveforms {
    /// The colour overview (`PWV4`).
    pub(crate) overview: Vec<u8>,
    /// The colour detail (`PWV5`).
    pub(crate) detail: Vec<u8>,
}

/// The `len` bytes at `from` in `file`; empty when that is more than `cap`
/// or the file ends first. A section that claims more than any real one, or
/// is cut short, is absent, as it is for the reader of whole files.
fn payload(file: &mut std::fs::File, from: u64, len: u64, cap: u64) -> std::io::Result<Vec<u8>> {
    if len > cap {
        return Ok(Vec::new());
    }
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    file.by_ref().take(len).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != len {
        bytes.clear();
    }
    Ok(bytes)
}

/// The overview's and the detail's bytes in the analysis file at `path`.
///
/// Reads the section frames and those two sections alone, in one walk,
/// seeking past the rest: the other full-resolution waveforms in the same
/// file are a hundred kilobytes and more. The walk ends once both are read,
/// at the end of the file, or at a frame that names lengths it cannot have,
/// keeping what it read before. Both empty when the file is not an analysis
/// file; an error only when the file cannot be read.
pub(crate) fn read_overview(path: &Path) -> std::io::Result<Waveforms> {
    const FRAME: u64 = rbl_anlz::SECTION_FRAME as u64;
    let (_, overview_tag, _) = crate::commands::waveform_layout(OVERVIEW);
    let (_, detail_tag, _) = crate::commands::waveform_layout(DETAIL);
    let mut found = Waveforms::default();
    let mut file = std::fs::File::open(path)?;
    let Some(head) = frame(&mut file)? else {
        return Ok(found);
    };
    let mut at = word(&head, 4);
    if !head.starts_with(b"PMAI") || at < FRAME {
        return Ok(found);
    }
    let (mut overview_seen, mut detail_seen) = (false, false);
    loop {
        file.seek(SeekFrom::Start(at))?;
        let Some(section) = frame(&mut file)? else {
            break;
        };
        let (header, len) = (word(&section, 4), word(&section, 8));
        // What `rbl_anlz::parse` refuses the whole file for. It also keeps
        // every section at least a frame long, so the walk always ends.
        if header < FRAME || header > len {
            break;
        }
        // The first section of each tag counts.
        if !overview_seen && section.starts_with(&overview_tag) {
            overview_seen = true;
            found.overview = payload(&mut file, at + header, len - header, MAX_OVERVIEW_BYTES)?;
        } else if !detail_seen && section.starts_with(&detail_tag) {
            detail_seen = true;
            found.detail = payload(&mut file, at + header, len - header, MAX_DETAIL_BYTES)?;
        }
        if overview_seen && detail_seen {
            break;
        }
        at += len;
    }
    Ok(found)
}

/// What tells one writing of a file from the next: when it was last
/// modified, in nanoseconds since the Unix epoch, and its size. `None` when
/// there is no such file.
fn stamp(file: &Path) -> Option<(u64, u64)> {
    let metadata = std::fs::metadata(file).ok()?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| u64::try_from(since.as_nanos()).unwrap_or(u64::MAX));
    Some((modified, metadata.len()))
}

/// One analysis file's outcome, and what it was read from.
// ponytail: serde_json parses a float to within one ulp unless its
// `float_roundtrip` feature is on, so a kept outcome can differ from a fresh
// read in the last bit; that only reorders tracks whose outcomes tie.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Entry {
    /// The overview file's [`stamp`] when it was read: an analysis written
    /// again, by this app or by rekordbox, changes it.
    modified: u64,
    size: u64,
    /// The track's length in seconds when it was read: the rule measures
    /// its windows in it, so another length is another outcome.
    duration: u32,
    /// The track's tempo in hundredths of a BPM when it was read: the rule
    /// looks for the beat at it, so another tempo is another outcome.
    bpm: u32,
    outcome: Buildup,
}

impl Entry {
    /// Whether the outcome keeps its own rule: no number in it is negative
    /// or not finite, which the sort relies on. One from a damaged file
    /// that still parses may not, and is read again.
    fn is_sound(&self) -> bool {
        let sound = |value: f64| value.is_finite() && value.is_sign_positive();
        match self.outcome {
            Buildup::NotAnalysed => true,
            Buildup::Drop { percent, before } => sound(percent) && sound(before),
            Buildup::NoDrop { calm } => sound(calm),
        }
    }
}

/// The file's content.
#[derive(Deserialize)]
struct Stored {
    version: u32,
    /// By the path of each analysis file.
    entries: HashMap<String, Entry>,
}

/// The entries of the store at `path`; none when there is no usable file.
fn read(path: &Path) -> HashMap<String, Entry> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(error = %e, path = %path.display(), "the build-up store could not be read; starting a new one");
            }
            return HashMap::new();
        }
    };
    match serde_json::from_slice::<Stored>(&bytes) {
        Ok(stored) if stored.version == VERSION => stored.entries,
        Ok(stored) => {
            tracing::info!(version = stored.version, "the build-up store is from another version; starting a new one");
            HashMap::new()
        }
        Err(e) => {
            tracing::warn!(error = %e, path = %path.display(), "the build-up store is damaged; starting a new one");
            HashMap::new()
        }
    }
}

#[derive(Default)]
struct Cache {
    /// `None` until the file has been read.
    entries: Option<HashMap<String, Entry>>,
    /// Whether `entries` holds something the file does not.
    unsaved: bool,
}

/// The build-up outcomes kept between runs, by analysis file.
///
/// An entry is one analysis file's outcome: it is identified by that file's
/// path, and holds only while the file's modification time and size and the
/// track's length and tempo are the ones it was read with. Anything else is
/// read from the analysis file again, which replaces the entry.
// ponytail: an entry whose file is gone is never dropped, so the file grows
// by about 200 bytes for every analysis file that is ever replaced by one at
// another path. If that shows, keep only the entries a whole-library read
// used.
pub struct Store {
    path: PathBuf,
    cache: Mutex<Cache>,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Self { path, cache: Mutex::new(Cache::default()) }
    }

    /// Runs `work` on the entries and the unsaved mark, reading the file
    /// first if it was not yet.
    fn with_entries<T>(&self, work: impl FnOnce(&mut HashMap<String, Entry>, &mut bool) -> T) -> T {
        let mut cache = self.cache.lock();
        let Cache { entries, unsaved } = &mut *cache;
        work(entries.get_or_insert_with(|| read(&self.path)), unsaved)
    }

    /// What the rule makes of the waveforms in `file`, for a track
    /// `duration` seconds long at `bpm_x100` hundredths of a BPM: the kept
    /// outcome while it holds, at the cost of one look at the file's
    /// metadata, and otherwise read from the file and kept. A file that is
    /// not there, or cannot be read, is not analysed and is not kept.
    pub fn outcome(&self, file: &Path, duration: u32, bpm_x100: u32) -> Buildup {
        let Some((modified, size)) = stamp(file) else {
            return Buildup::NotAnalysed;
        };
        let key = file.to_string_lossy();
        let kept = self.with_entries(|entries, _| entries.get(&*key).copied());
        let holds = |entry: &Entry| {
            entry.modified == modified
                && entry.size == size
                && entry.duration == duration
                && entry.bpm == bpm_x100
                && entry.is_sound()
        };
        if let Some(entry) = kept.filter(holds) {
            return entry.outcome;
        }
        // The file is read with the store unlocked: other rows go on.
        let Ok(waveforms) = read_overview(file) else {
            return Buildup::NotAnalysed;
        };
        let bpm = f64::from(bpm_x100) / 100.0;
        let outcome = Buildup::with_beat(&waveforms.overview, &waveforms.detail, duration, bpm);
        self.with_entries(|entries, unsaved| {
            entries.insert(key.into_owned(), Entry { modified, size, duration, bpm: bpm_x100, outcome });
            *unsaved = true;
        });
        outcome
    }

    /// Writes the entries to the file when it does not hold them all.
    ///
    /// The file is replaced whole ([`crate::durable::write`]), so a crash
    /// leaves the old one or the new one and never part of one. A file that
    /// cannot be written costs the next launch its head start and nothing
    /// else, and the next save tries again.
    pub fn save(&self) {
        let bytes = {
            let mut cache = self.cache.lock();
            if !cache.unsaved {
                return;
            }
            let Some(entries) = cache.entries.as_ref() else {
                return;
            };
            let bytes = serde_json::to_vec(&serde_json::json!({ "version": VERSION, "entries": entries }));
            cache.unsaved = false;
            bytes
        };
        // Written with the store unlocked: rows on screen go on.
        let written = bytes.map_err(std::io::Error::from).and_then(|bytes| self.write(&bytes));
        if let Err(e) = written {
            tracing::warn!(error = %e, path = %self.path.display(), "the build-up store could not be saved; the analysis files are read again next time");
            self.cache.lock().unsaved = true;
        }
    }

    fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            crate::durable::create_dir_all(dir)?;
        }
        crate::durable::write(&self.path, bytes)
    }
}

#[cfg(test)]
#[allow(clippy::pedantic, clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::time::Duration;

    use rbl_index::{SortColumn, TrackSource, ViewSpec};

    use super::*;
    use crate::state::AppState;

    type Segments = &'static [(usize, (u8, u8, u8))];

    /// A long build-up, a short one, none, and silence: `(columns, colour)`
    /// runs of a 1,200-column overview, every column at full height, so the
    /// mean height before any drop is exactly 1. The outcomes below are the
    /// reference definition's for a track of 300 seconds.
    const LONG: Segments = &[(600, (10, 200, 10)), (600, (200, 10, 0))];
    const SHORT: Segments = &[(240, (10, 10, 200)), (960, (200, 10, 0))];
    const FULL: Segments = &[(1200, (200, 10, 0))];
    const SILENT: Segments = &[(1200, (0, 0, 0))];

    fn at(percent: f64) -> Buildup {
        Buildup::Drop { percent, before: 1.0 }
    }

    /// A drop at  of the 1,200, as the rule computes its percent.
    fn column(column: u32) -> Buildup {
        at(f64::from(column) * 100.0 / 1200.0)
    }

    const NO_DROP: Buildup = Buildup::NoDrop { calm: 0.0 };

    /// The tests' tracks' tempo, in hundredths of a BPM. With [`ext`] (no
    /// colour detail) the overview alone decides; with [`ext_with`] the
    /// tempo selects the beat rule. It also decides which kept outcomes
    /// hold.
    const TEMPO: u32 = 12_800;

    fn colour(segments: Segments) -> Vec<u8> {
        segments
            .iter()
            .flat_map(|&(count, (red, green, blue))| {
                let height = if (red, green, blue) == (0, 0, 0) { 0 } else { 127 };
                [height, 0, 0, red, green, blue].repeat(count)
            })
            .collect()
    }

    /// An `.EXT` with a scrolling waveform first and the overview last, so
    /// a file cut short loses the overview. It has no colour detail, so the
    /// outcomes are the overview-only rule's.
    fn ext(overview: &[u8]) -> Vec<u8> {
        let mut file = rbl_anlz::AnlzBuilder::new();
        file.path("/music/a.mp3").waveform_scroll(b"PWV3", 1, &vec![9; 300_000]).waveform_scroll(b"PWV4", 6, overview);
        file.finish()
    }

    /// An `.EXT` with a scrolling waveform, the overview, and the colour
    /// detail last, so a file cut short loses the detail first.
    fn ext_with(overview: &[u8], detail: &[u8]) -> Vec<u8> {
        let mut file = rbl_anlz::AnlzBuilder::new();
        file.path("/music/a.mp3")
            .waveform_scroll(b"PWV3", 1, &vec![9; 300_000])
            .waveform_scroll(b"PWV4", 6, overview)
            .waveform_scroll(b"PWV5", 2, detail);
        file.finish()
    }

    /// A colour detail of `entries` entries that counts up, so a misplaced
    /// byte shows.
    fn counting(entries: usize) -> Vec<u8> {
        (0..entries).flat_map(|entry| (entry as u16).to_be_bytes()).collect()
    }

    /// A colour detail of four minutes without any red: no beat at any
    /// tempo.
    fn beatless() -> Vec<u8> {
        vec![0; 240 * 150 * 2]
    }

    fn modified(file: &Path) -> std::time::SystemTime {
        std::fs::metadata(file).unwrap().modified().unwrap()
    }

    /// Writes `bytes` to `file` and dates it `modified`.
    fn write_dated(file: &Path, bytes: &[u8], modified: std::time::SystemTime) {
        std::fs::write(file, bytes).unwrap();
        std::fs::OpenOptions::new().write(true).open(file).unwrap().set_modified(modified).unwrap();
    }

    #[test]
    fn the_overview_is_read_from_an_ext_as_the_whole_file_reader_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ANLZ0000.EXT");
        std::fs::write(&file, ext(&colour(LONG))).unwrap();
        let read = read_overview(&file).unwrap();
        assert_eq!(read.overview, colour(LONG));
        assert_eq!(read.detail, Vec::<u8>::new(), "no colour detail");
        let whole = rbl_anlz::Anlz::read(&file).unwrap();
        assert_eq!(whole.waveform(b"PWV4").unwrap(), (6, read.overview.as_slice()));
    }

    #[test]
    fn the_overview_and_the_colour_detail_are_read_in_the_same_walk() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ANLZ0000.EXT");
        let detail = counting(36_000);
        std::fs::write(&file, ext_with(&colour(LONG), &detail)).unwrap();
        let read = read_overview(&file).unwrap();
        assert_eq!(read, Waveforms { overview: colour(LONG), detail: detail.clone() });
        let whole = rbl_anlz::Anlz::read(&file).unwrap();
        assert_eq!(whole.waveform(b"PWV5").unwrap(), (2, read.detail.as_slice()));

        // The detail before the overview, as rekordbox writes them, reads
        // the same.
        let mut first = rbl_anlz::AnlzBuilder::new();
        first
            .path("/music/a.mp3")
            .waveform_scroll(b"PWV3", 1, &[9; 300])
            .waveform_scroll(b"PWV5", 2, &detail)
            .waveform_scroll(b"PWV4", 6, &colour(LONG));
        std::fs::write(&file, first.finish()).unwrap();
        assert_eq!(read_overview(&file).unwrap(), Waveforms { overview: colour(LONG), detail });
    }

    #[test]
    fn a_cut_short_or_oversized_colour_detail_is_absent_and_the_overview_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ANLZ0000.EXT");
        let detail = counting(36_000);
        let whole = ext_with(&colour(LONG), &detail);
        // The detail's section: a 12-byte frame, 12 more header bytes, then
        // the entries.
        let section = whole.len() - detail.len() - 24;
        let kept = Waveforms { overview: colour(LONG), detail: Vec::new() };
        // Cut short inside the entries, inside the header, inside the frame.
        for keep in [whole.len() - 1, section + 24 + 1, section + 18, section + 5] {
            std::fs::write(&file, &whole[..keep]).unwrap();
            assert_eq!(read_overview(&file).unwrap(), kept, "{keep} bytes");
        }
        // A section that claims more than the longest detail read.
        let mut oversized = whole.clone();
        let claimed = u32::try_from(MAX_DETAIL_BYTES + 24 + 1).unwrap();
        oversized[section + 8..section + 12].copy_from_slice(&claimed.to_be_bytes());
        std::fs::write(&file, oversized).unwrap();
        assert_eq!(read_overview(&file).unwrap(), kept);
    }

    #[test]
    fn a_file_without_a_whole_overview_reads_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ANLZ0000.EXT");
        let whole = ext(&colour(LONG));

        // No overview section at all.
        let mut bare = rbl_anlz::AnlzBuilder::new();
        bare.path("/music/a.mp3").waveform_scroll(b"PWV3", 1, &[9; 300]);
        std::fs::write(&file, bare.finish()).unwrap();
        assert_eq!(read_overview(&file).unwrap(), Waveforms::default());

        // Cut short inside the overview, and before its frame.
        for keep in [whole.len() - 1, whole.len() - 3_000, 200, 12, 5, 0] {
            std::fs::write(&file, &whole[..keep]).unwrap();
            assert_eq!(read_overview(&file).unwrap().overview, Vec::<u8>::new(), "{keep} bytes");
        }

        // Not an analysis file, and a frame that names lengths it cannot have.
        std::fs::write(&file, b"this is not an analysis file at all").unwrap();
        assert_eq!(read_overview(&file).unwrap(), Waveforms::default());
        let mut bad = whole.clone();
        let header_len = u32::from_be_bytes(bad[4..8].try_into().unwrap()) as usize;
        bad[header_len + 4..header_len + 8].copy_from_slice(&3_u32.to_be_bytes());
        std::fs::write(&file, bad).unwrap();
        assert_eq!(read_overview(&file).unwrap(), Waveforms::default());

        assert!(read_overview(&dir.path().join("gone.EXT")).is_err(), "a file that cannot be read is not an empty one");
    }

    #[test]
    fn an_outcome_is_kept_across_a_restart_and_read_again_when_its_file_or_length_changes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ANLZ0000.EXT");
        let path = dir.path().join("state").join(FILE);
        std::fs::write(&file, ext(&colour(LONG))).unwrap();
        let written = modified(&file);

        let store = Store::new(path.clone());
        assert_eq!(store.outcome(&file, 300, TEMPO), column(605));
        store.save();

        // Another overview under the same date and size: only the kept
        // outcome can still say column 605, so the file was not read again.
        write_dated(&file, &ext(&colour(FULL)), written);
        assert_eq!(store.outcome(&file, 300, TEMPO), column(605));
        let again = Store::new(path.clone());
        assert_eq!(again.outcome(&file, 300, TEMPO), column(605), "kept across a restart");

        // The track's length changed: read again, for that length.
        assert_eq!(again.outcome(&file, 30, TEMPO), column(49));
        let rewritten = written + Duration::from_secs(5);
        write_dated(&file, &ext(&colour(LONG)), rewritten);
        assert_eq!(again.outcome(&file, 30, TEMPO), column(647), "an analysis written again is read again");
        again.save();

        // Analysed again with waveforms of another size.
        let mut longer = rbl_anlz::AnlzBuilder::new();
        longer.path("/music/a.mp3").waveform_scroll(b"PWV3", 1, &[9; 600]).waveform_scroll(b"PWV4", 6, &colour(SILENT));
        write_dated(&file, &longer.finish(), rewritten);
        let last = Store::new(path);
        assert_eq!(last.outcome(&file, 30, TEMPO), NO_DROP);
    }

    #[test]
    fn an_outcome_holds_only_for_the_tempo_it_was_read_at() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ANLZ0000.EXT");
        std::fs::write(&file, ext_with(&colour(LONG), &beatless())).unwrap();
        let written = modified(&file);

        // At a tempo, a detail without a beat is all build-up; without a
        // tempo the overview alone decides, read again.
        let store = Store::new(dir.path().join(FILE));
        let beat_rule = store.outcome(&file, 300, TEMPO);
        assert!(matches!(beat_rule, Buildup::NoDrop { calm } if calm > 0.0), "{beat_rule:?}");
        assert_eq!(store.outcome(&file, 300, 0), column(605));

        // Another overview under the same date and size: only the kept
        // outcome can still say column 605. It holds at the tempo it was
        // read at, and another tempo reads the file again.
        write_dated(&file, &ext_with(&colour(FULL), &beatless()), written);
        assert_eq!(store.outcome(&file, 300, 0), column(605));
        let again = store.outcome(&file, 300, TEMPO);
        assert!(matches!(again, Buildup::NoDrop { .. }), "{again:?}");
        assert_eq!(store.outcome(&file, 300, 0), column(5), "read again for the tempo before");
    }

    #[test]
    fn the_store_is_written_as_version_four_with_each_entrys_tempo() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ANLZ0000.EXT");
        let path = dir.path().join(FILE);
        std::fs::write(&file, ext_with(&colour(LONG), &beatless())).unwrap();
        let store = Store::new(path.clone());
        let outcome = store.outcome(&file, 300, TEMPO);
        store.save();
        let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(kept["version"], 4);
        assert_eq!(kept["entries"][&*file.to_string_lossy()]["bpm"], TEMPO);
        assert_eq!(Store::new(path).outcome(&file, 300, TEMPO), outcome, "kept across a restart");
    }

    #[test]
    fn a_track_without_an_overview_is_not_analysed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let store = Store::new(path.clone());
        assert_eq!(store.outcome(&dir.path().join("gone.EXT"), 300, TEMPO), Buildup::NotAnalysed);
        store.save();
        assert!(!path.exists(), "a file that is not there is not kept");

        // An `.EXT` with no overview is kept as not analysed, so it is not
        // opened on every sort.
        let file = dir.path().join("ANLZ0000.EXT");
        let mut bare = rbl_anlz::AnlzBuilder::new();
        bare.path("/music/a.mp3");
        std::fs::write(&file, bare.finish()).unwrap();
        assert_eq!(store.outcome(&file, 300, TEMPO), Buildup::NotAnalysed);
        store.save();
        let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(kept["entries"][&*file.to_string_lossy()]["outcome"], "notAnalysed");
    }

    #[test]
    fn a_damaged_or_foreign_store_is_ignored_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ANLZ0000.EXT");
        std::fs::write(&file, ext(&colour(LONG))).unwrap();
        let path = dir.path().join(FILE);
        let (stamped, size) = stamp(&file).unwrap();
        let key = file.to_string_lossy().into_owned();
        let entry = |outcome: serde_json::Value| {
            serde_json::json!({ key.clone(): { "modified": stamped, "size": size, "duration": 300, "bpm": TEMPO, "outcome": outcome } })
        };
        let wrong = serde_json::json!({ "drop": { "percent": 7.0, "before": 1.0 } });
        let unsound = serde_json::json!({ "drop": { "percent": -7.0, "before": 1.0 } });
        // An outcome of the first version, the bass of the three-band overview.
        let first = serde_json::json!({ "drop": { "column": 7, "columns": 1200 } });

        // A sound entry of this version is believed, which is what makes
        // the cases after it mean something.
        let believed = serde_json::json!({ "version": VERSION, "entries": entry(wrong.clone()) });
        std::fs::write(&path, serde_json::to_vec(&believed).unwrap()).unwrap();
        assert_eq!(Store::new(path.clone()).outcome(&file, 300, TEMPO), at(7.0));

        let contents: [Vec<u8>; 7] = [
            b"{\"version\":2,\"entries\":{\"cut sho".to_vec(),
            Vec::new(),
            b"[1, 2, 3]".to_vec(),
            serde_json::to_vec(&serde_json::json!({ "version": VERSION + 1, "entries": entry(wrong.clone()) })).unwrap(),
            serde_json::to_vec(&serde_json::json!({ "version": 1, "entries": entry(wrong) })).unwrap(),
            serde_json::to_vec(&serde_json::json!({ "version": 1, "entries": entry(first) })).unwrap(),
            serde_json::to_vec(&serde_json::json!({ "version": VERSION, "entries": entry(unsound) })).unwrap(),
        ];
        for content in contents {
            std::fs::write(&path, &content).unwrap();
            let store = Store::new(path.clone());
            assert_eq!(store.outcome(&file, 300, TEMPO), column(605), "{}", String::from_utf8_lossy(&content));
            store.save();
            assert_eq!(Store::new(path.clone()).with_entries(|entries, _| entries.len()), 1, "replaced by a file that reads");
        }

        // A folder where the file should be: nothing is kept, nothing fails.
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir_all(&path).unwrap();
        let store = Store::new(path);
        assert_eq!(store.outcome(&file, 300, TEMPO), column(605));
        store.save();
        assert_eq!(store.outcome(&file, 300, TEMPO), column(605));
    }

    /// A fixture library whose first tracks are analysed, each 300 seconds
    /// long: 0 a long build-up, 1 full strength from the start, 2 silence,
    /// 3 a path with no file, 5 a path outside the share root with a file
    /// there. Track 4's analysis is registered after the index is read.
    struct Fixture {
        _dir: tempfile::TempDir,
        location: rbl_db::LibraryLocation,
        backups: PathBuf,
    }

    const FRESH: &str = "/PIONEER/USBANLZ/004/ANLZ0000.DAT";

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let location = rbl_db::fixture::build(&dir.path().join("library"), rbl_db::fixture::Shape::default()).unwrap();
            for (index, segments) in [(0, Some(LONG)), (1, Some(FULL)), (2, Some(SILENT)), (3, None)] {
                let relative = format!("/PIONEER/USBANLZ/{index:03}/ANLZ0000.DAT");
                rbl_db::fixture::set_analysis_path(&location, index, &relative).unwrap();
                if let Some(segments) = segments {
                    Self::put(&location, &relative, segments);
                }
            }
            Self::put(&location, FRESH, SHORT);
            rbl_db::fixture::set_analysis_path(&location, 5, "/../outside/ANLZ0000.DAT").unwrap();
            let outside = dir.path().join("library").join("outside");
            std::fs::create_dir_all(&outside).unwrap();
            std::fs::write(outside.join("ANLZ0000.EXT"), ext(&colour(LONG))).unwrap();
            Self { backups: dir.path().join("backups"), _dir: dir, location }
        }

        fn overview(location: &rbl_db::LibraryLocation, relative: &str) -> PathBuf {
            overview_file(&location.share_root, relative).unwrap()
        }

        fn put(location: &rbl_db::LibraryLocation, relative: &str, segments: Segments) {
            let file = Self::overview(location, relative);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, ext(&colour(segments))).unwrap();
        }

        /// The app as it starts: the library read, and track 4 analysed.
        fn launch(&self) -> AppState {
            let state = AppState::with_backups(&self.backups);
            let db = rbl_db::Library::open(self.location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
            state.set_library_from_db(rbl_index::load(&db).unwrap().0, false, 0, &db).unwrap();
            let dat = rbl_anlz::resolve(&self.location.share_root, FRESH).unwrap();
            state.note_analysis(&rbl_db::fixture::track_id(4), FRESH, &dat);
            state
        }
    }

    /// The fixture's track indices in the order a sort by the Preview column
    /// shows them, leaving out the tracks past the first six.
    fn sorted(state: &AppState, descending: bool) -> Vec<usize> {
        let spec = ViewSpec {
            source: TrackSource::Collection,
            sort: SortColumn::Buildup,
            descending,
            query: String::new(),
            filter: Default::default(),
        };
        let (view, ..) = state.open_view(&spec).unwrap();
        let library = state.library().unwrap();
        let view = state.view(view).unwrap();
        let index = |row: u32| (0..6).find(|&index| library.row_of(&rbl_db::fixture::track_id(index)) == Some(row));
        view.rows.iter().filter_map(|&row| index(row)).collect()
    }

    /// The outcomes a sort read for the fixture's tracks `indices`.
    fn outcomes(state: &AppState, indices: std::ops::Range<usize>) -> Vec<Buildup> {
        let library = state.library().unwrap();
        let all = library.buildup().unwrap();
        indices.map(|index| all[library.row_of(&rbl_db::fixture::track_id(index)).unwrap() as usize]).collect()
    }

    #[test]
    fn a_sort_by_the_preview_column_reads_the_overviews_and_orders_by_build_up() {
        let fixture = Fixture::new();
        let state = fixture.launch();
        // No drop, the longest build-up, the shorter one, none, then the
        // tracks that are not analysed: no file, and a path that leaves the
        // share root. Ascending is the same order reversed.
        assert_eq!(sorted(&state, true), vec![2, 0, 4, 1, 5, 3]);
        assert_eq!(sorted(&state, false), vec![3, 5, 1, 4, 0, 2]);
        assert_eq!(
            outcomes(&state, 0..6),
            [column(605), column(5), NO_DROP, Buildup::NotAnalysed, column(245), Buildup::NotAnalysed],
        );
    }

    #[test]
    fn a_sort_of_queued_tracks_by_the_preview_column_reads_the_overviews_itself() {
        use tauri::Manager as _;

        let fixture = Fixture::new();
        let app = tauri::test::mock_app();
        app.manage(std::sync::Arc::new(fixture.launch()));
        let queued: Vec<String> = (0..6).map(rbl_db::fixture::track_id).collect();
        let sorted = tauri::async_runtime::block_on(crate::commands::sort_tracks(app.state(), queued, "preview".to_owned(), true));
        assert_eq!(sorted.unwrap(), [2, 0, 4, 1, 5, 3].map(rbl_db::fixture::track_id));
    }

    #[test]
    fn the_first_sort_after_a_start_uses_what_was_kept() {
        let fixture = Fixture::new();
        assert_eq!(sorted(&fixture.launch(), true), vec![2, 0, 4, 1, 5, 3]);

        // Track 1's file now holds a long build-up under its old date and
        // size, and track 0's is analysed again as full strength.
        let one = Fixture::overview(&fixture.location, "/PIONEER/USBANLZ/001/ANLZ0000.DAT");
        write_dated(&one, &ext(&colour(LONG)), modified(&one));
        let zero = Fixture::overview(&fixture.location, "/PIONEER/USBANLZ/000/ANLZ0000.DAT");
        write_dated(&zero, &ext(&colour(FULL)), modified(&zero) + Duration::from_secs(5));

        let state = fixture.launch();
        // Track 1 keeps its outcome, which only the store can still hold;
        // track 0 is read again and ties with it, in row order.
        assert_eq!(sorted(&state, false), vec![3, 5, 0, 1, 4, 2]);
        assert_eq!(outcomes(&state, 0..2), [column(5), column(5)]);
    }

    #[test]
    fn a_sort_reads_each_track_at_its_own_tempo() {
        let fixture = Fixture::new();
        // Track 0, 128 BPM in the fixture library, now has a colour detail
        // without a beat: the beat rule makes it all build-up, at the loud
        // level the reference definition gives (`reference3.py`, 300
        // seconds, 128 BPM). Without the tempo it would fall back to the
        // overview alone, column 605.
        let zero = Fixture::overview(&fixture.location, "/PIONEER/USBANLZ/000/ANLZ0000.DAT");
        std::fs::write(&zero, ext_with(&colour(LONG), &beatless())).unwrap();
        let state = fixture.launch();
        let library = state.library().unwrap();
        let row = library.row_of(&rbl_db::fixture::track_id(0)).unwrap() as usize;
        assert_eq!(library.bpm_x100[row], 12_800, "the tempo the expected outcome is for");
        // Both beatless tracks first, the calmer, silence, before it.
        assert_eq!(sorted(&state, true), vec![2, 0, 4, 1, 5, 3]);
        assert_eq!(outcomes(&state, 0..1), [Buildup::NoDrop { calm: 0.9523809523809632 }]);
    }

    #[test]
    fn a_single_track_is_read_through_the_store_without_reading_the_library() {
        let fixture = Fixture::new();
        let state = fixture.launch();
        let library = state.library().unwrap();
        let row = library.row_of(&rbl_db::fixture::track_id(0)).unwrap();
        // No sort has read the library, yet the track's own outcome is found.
        assert!(library.buildup().is_none());
        assert_eq!(state.computed_buildup(&library, row), column(605));
        assert!(library.buildup().is_none(), "one track was read, not the library");
        // A retired snapshot gets nothing, so the two paths differ.
        let db = rbl_db::Library::open(fixture.location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
        state.set_library_from_db(rbl_index::load(&db).unwrap().0, false, 0, &db).unwrap();
        assert_eq!(state.computed_buildup(&library, row), Buildup::NotAnalysed);
    }

    #[test]
    fn a_retired_snapshot_reads_nothing() {
        let fixture = Fixture::new();
        let state = fixture.launch();
        let old = state.library().unwrap();
        let db = rbl_db::Library::open(fixture.location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
        state.set_library_from_db(rbl_index::load(&db).unwrap().0, false, 0, &db).unwrap();
        state.ensure_buildup(&old);
        assert!(old.buildup().is_none());
    }
}
