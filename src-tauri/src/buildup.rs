//! The length of each track's build-up, for the browser's Preview column:
//! read from the analysis files and kept on disk between runs.
//!
//! The heuristic is [`rbl_index::buildup`]. This module gives it what it
//! reads, the bass byte of each column of a track's three-band overview
//! ([`read_bass`]), and keeps what it found in a file of the app's own
//! ([`Store`]), so only the first sort ever reads every analysis file.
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

/// What the file holds outcomes of: this format, read by this heuristic. A
/// file with another number is ignored, so raise it whenever
/// [`rbl_index::buildup::first_drop`] or one of its constants changes, or
/// the outcomes kept from before would outlive the change.
const VERSION: u32 = 1;

/// The waveform the heuristic reads: the three-band overview the browser's
/// preview is drawn from, so a drop's column is a column of that drawing.
const OVERVIEW: &str = "bands";

/// The longest overview that is read. A real one is 3,600 bytes; a section
/// that claims more than this is not one.
const MAX_OVERVIEW_BYTES: u64 = 1 << 20;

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

/// The bass byte of each column of the overview in the analysis file at
/// `path`.
///
/// Reads the section frames and the overview alone, seeking past the rest:
/// the full-resolution waveform in the same file is a hundred kilobytes and
/// more. Empty when the file holds no overview, or is not an analysis file;
/// an error only when the file cannot be read.
pub(crate) fn read_bass(path: &Path) -> std::io::Result<Vec<u8>> {
    const FRAME: u64 = rbl_anlz::SECTION_FRAME as u64;
    let (_, tag, stride) = crate::commands::waveform_layout(OVERVIEW);
    let mut file = std::fs::File::open(path)?;
    let Some(head) = frame(&mut file)? else {
        return Ok(Vec::new());
    };
    let mut at = word(&head, 4);
    if !head.starts_with(b"PMAI") || at < FRAME {
        return Ok(Vec::new());
    }
    loop {
        file.seek(SeekFrom::Start(at))?;
        let Some(section) = frame(&mut file)? else {
            return Ok(Vec::new());
        };
        let (header, len) = (word(&section, 4), word(&section, 8));
        // What `rbl_anlz::parse` refuses the whole file for. It also keeps
        // every section at least a frame long, so the walk always ends.
        if header < FRAME || header > len {
            return Ok(Vec::new());
        }
        if section.starts_with(&tag) {
            let payload = len - header;
            if payload > MAX_OVERVIEW_BYTES {
                return Ok(Vec::new());
            }
            file.seek(SeekFrom::Start(at + header))?;
            let mut bytes = Vec::new();
            file.by_ref().take(payload).read_to_end(&mut bytes)?;
            // A section cut short is no overview, as it is for the reader
            // of whole files.
            if bytes.len() as u64 != payload {
                return Ok(Vec::new());
            }
            return Ok(bytes.chunks_exact(stride).filter_map(|column| column.first().copied()).collect());
        }
        at += len;
    }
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

/// One overview's outcome, and what it was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    /// The overview file's [`stamp`] when it was read: an analysis written
    /// again, by this app or by rekordbox, changes it.
    modified: u64,
    size: u64,
    /// The track's length in seconds when it was read: the heuristic
    /// measures its windows in it, so another length is another outcome.
    duration: u32,
    outcome: Buildup,
}

impl Entry {
    /// Whether the outcome keeps its own rule. One from a damaged file that
    /// still parses may not, and is read again.
    fn is_sound(&self) -> bool {
        !matches!(self.outcome, Buildup::Drop { column, columns } if column >= columns)
    }
}

/// The file's content.
#[derive(Deserialize)]
struct Stored {
    version: u32,
    /// By the path of each overview file.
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

/// The build-up outcomes kept between runs, by overview file.
///
/// An entry is one overview file's outcome: it is identified by that file's
/// path, and holds only while the file's modification time and size and the
/// track's length are the ones it was read with. Anything else is read from
/// the analysis file again, which replaces the entry.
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

    /// What the heuristic makes of the overview in `file`, for a track
    /// `duration` seconds long: the kept outcome while it holds, at the cost
    /// of one look at the file's metadata, and otherwise read from the file
    /// and kept. A file that is not there, or cannot be read, is not
    /// analysed and is not kept.
    pub fn outcome(&self, file: &Path, duration: u32) -> Buildup {
        let Some((modified, size)) = stamp(file) else {
            return Buildup::NotAnalysed;
        };
        let key = file.to_string_lossy();
        let kept = self.with_entries(|entries, _| entries.get(&*key).copied());
        let holds = |entry: &Entry| {
            entry.modified == modified && entry.size == size && entry.duration == duration && entry.is_sound()
        };
        if let Some(entry) = kept.filter(holds) {
            return entry.outcome;
        }
        // The file is read with the store unlocked: other rows go on.
        let Ok(low) = read_bass(file) else {
            return Buildup::NotAnalysed;
        };
        let outcome = Buildup::of(&low, duration);
        self.with_entries(|entries, unsaved| {
            entries.insert(key.into_owned(), Entry { modified, size, duration, outcome });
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

    /// A long build-up, a short one, none, and no bass at all: `(columns,
    /// bass level)` runs of a 1,200-column overview. The columns below are
    /// the reference definition's for a track of 300 seconds.
    const LONG: &[(usize, u8)] = &[(600, 5), (600, 40)];
    const SHORT: &[(usize, u8)] = &[(200, 24), (1000, 40)];
    const FULL: &[(usize, u8)] = &[(1200, 40)];
    const SILENT: &[(usize, u8)] = &[(1200, 0)];

    fn at(column: u32) -> Buildup {
        Buildup::Drop { column, columns: 1200 }
    }

    fn low(segments: &[(usize, u8)]) -> Vec<u8> {
        segments.iter().flat_map(|&(count, level)| std::iter::repeat_n(level, count)).collect()
    }

    /// A `.2EX` in the order rekordbox writes one: the path, the
    /// full-resolution waveform, then the overview, three bytes a column.
    fn two_ex(low: &[u8]) -> Vec<u8> {
        let overview: Vec<u8> = low.iter().flat_map(|&level| [level, 1, 2]).collect();
        let mut file = rbl_anlz::AnlzBuilder::new();
        file.path("/music/a.mp3").waveform_scroll(b"PWV7", 3, &vec![9; 150_000]).waveform_scroll(b"PWV6", 3, &overview);
        file.finish()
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
    fn the_bass_bytes_are_read_from_a_2ex_as_the_whole_file_reader_reads_them() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ANLZ0000.2EX");
        std::fs::write(&file, two_ex(&low(LONG))).unwrap();
        let bass = read_bass(&file).unwrap();
        assert_eq!(bass, low(LONG));
        let whole = rbl_anlz::Anlz::read(&file).unwrap();
        let (_, overview) = whole.waveform(b"PWV6").unwrap();
        assert_eq!(bass, overview.iter().step_by(3).copied().collect::<Vec<_>>());
    }

    #[test]
    fn a_file_without_a_whole_overview_has_no_bass_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ANLZ0000.2EX");
        let whole = two_ex(&low(LONG));

        // No overview section at all.
        let mut bare = rbl_anlz::AnlzBuilder::new();
        bare.path("/music/a.mp3").waveform_scroll(b"PWV7", 3, &[9; 300]);
        std::fs::write(&file, bare.finish()).unwrap();
        assert_eq!(read_bass(&file).unwrap(), Vec::<u8>::new());

        // Cut short inside the overview, and before its frame.
        for keep in [whole.len() - 1, whole.len() - 3_000, 200, 12, 5, 0] {
            std::fs::write(&file, &whole[..keep]).unwrap();
            assert_eq!(read_bass(&file).unwrap(), Vec::<u8>::new(), "{keep} bytes");
        }

        // Not an analysis file, and a frame that names lengths it cannot have.
        std::fs::write(&file, b"this is not an analysis file at all").unwrap();
        assert_eq!(read_bass(&file).unwrap(), Vec::<u8>::new());
        let mut bad = whole.clone();
        let header_len = u32::from_be_bytes(bad[4..8].try_into().unwrap()) as usize;
        bad[header_len + 4..header_len + 8].copy_from_slice(&3_u32.to_be_bytes());
        std::fs::write(&file, bad).unwrap();
        assert_eq!(read_bass(&file).unwrap(), Vec::<u8>::new());

        assert!(read_bass(&dir.path().join("gone.2EX")).is_err(), "a file that cannot be read is not an empty one");
    }

    #[test]
    fn an_outcome_is_kept_across_a_restart_and_read_again_when_its_file_or_length_changes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ANLZ0000.2EX");
        let path = dir.path().join("state").join(FILE);
        std::fs::write(&file, two_ex(&low(LONG))).unwrap();
        let written = modified(&file);

        let store = Store::new(path.clone());
        assert_eq!(store.outcome(&file, 300), at(602));
        store.save();

        // Another overview under the same date and size: only the kept
        // outcome can still say 602, so the file was not read again.
        write_dated(&file, &two_ex(&low(FULL)), written);
        assert_eq!(store.outcome(&file, 300), at(602));
        let again = Store::new(path.clone());
        assert_eq!(again.outcome(&file, 300), at(602), "kept across a restart");

        // The track's length changed: read again, for that length.
        assert_eq!(again.outcome(&file, 30), at(0));
        let rewritten = written + Duration::from_secs(5);
        write_dated(&file, &two_ex(&low(LONG)), rewritten);
        assert_eq!(again.outcome(&file, 30), at(618), "an analysis written again is read again");
        again.save();

        // Analysed again with a waveform of another size.
        let mut longer = rbl_anlz::AnlzBuilder::new();
        let overview: Vec<u8> = low(SILENT).iter().flat_map(|&level| [level, 1, 2]).collect();
        longer.path("/music/a.mp3").waveform_scroll(b"PWV7", 3, &[9; 600]).waveform_scroll(b"PWV6", 3, &overview);
        write_dated(&file, &longer.finish(), rewritten);
        let last = Store::new(path);
        assert_eq!(last.outcome(&file, 30), Buildup::NoDrop);
    }

    #[test]
    fn a_track_without_an_overview_is_not_analysed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let store = Store::new(path.clone());
        assert_eq!(store.outcome(&dir.path().join("gone.2EX"), 300), Buildup::NotAnalysed);
        store.save();
        assert!(!path.exists(), "a file that is not there is not kept");

        // A `.2EX` with no overview is kept as not analysed, so it is not
        // opened on every sort.
        let file = dir.path().join("ANLZ0000.2EX");
        let mut bare = rbl_anlz::AnlzBuilder::new();
        bare.path("/music/a.mp3");
        std::fs::write(&file, bare.finish()).unwrap();
        assert_eq!(store.outcome(&file, 300), Buildup::NotAnalysed);
        store.save();
        let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(kept["entries"][&*file.to_string_lossy()]["outcome"], "notAnalysed");
    }

    #[test]
    fn a_damaged_or_foreign_store_is_ignored_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ANLZ0000.2EX");
        std::fs::write(&file, two_ex(&low(LONG))).unwrap();
        let path = dir.path().join(FILE);
        let (stamped, size) = stamp(&file).unwrap();
        let key = file.to_string_lossy().into_owned();
        let entry = |outcome: serde_json::Value| {
            serde_json::json!({ key.clone(): { "modified": stamped, "size": size, "duration": 300, "outcome": outcome } })
        };
        let wrong = serde_json::json!({ "drop": { "column": 7, "columns": 1200 } });
        let unsound = serde_json::json!({ "drop": { "column": 1200, "columns": 1200 } });

        // A sound entry of this version is believed, which is what makes
        // the cases after it mean something.
        let believed = serde_json::json!({ "version": VERSION, "entries": entry(wrong.clone()) });
        std::fs::write(&path, serde_json::to_vec(&believed).unwrap()).unwrap();
        assert_eq!(Store::new(path.clone()).outcome(&file, 300), at(7));

        let contents: [Vec<u8>; 5] = [
            b"{\"version\":1,\"entries\":{\"cut sho".to_vec(),
            Vec::new(),
            b"[1, 2, 3]".to_vec(),
            serde_json::to_vec(&serde_json::json!({ "version": VERSION + 1, "entries": entry(wrong) })).unwrap(),
            serde_json::to_vec(&serde_json::json!({ "version": VERSION, "entries": entry(unsound) })).unwrap(),
        ];
        for content in contents {
            std::fs::write(&path, &content).unwrap();
            let store = Store::new(path.clone());
            assert_eq!(store.outcome(&file, 300), at(602), "{}", String::from_utf8_lossy(&content));
            store.save();
            assert_eq!(Store::new(path.clone()).with_entries(|entries, _| entries.len()), 1, "replaced by a file that reads");
        }

        // A folder where the file should be: nothing is kept, nothing fails.
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir_all(&path).unwrap();
        let store = Store::new(path);
        assert_eq!(store.outcome(&file, 300), at(602));
        store.save();
        assert_eq!(store.outcome(&file, 300), at(602));
    }

    /// A fixture library whose first tracks are analysed, each 300 seconds
    /// long: 0 a long build-up, 1 full strength from the start, 2 no bass,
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
            std::fs::write(outside.join("ANLZ0000.2EX"), two_ex(&low(LONG))).unwrap();
            Self { backups: dir.path().join("backups"), _dir: dir, location }
        }

        fn overview(location: &rbl_db::LibraryLocation, relative: &str) -> PathBuf {
            overview_file(&location.share_root, relative).unwrap()
        }

        fn put(location: &rbl_db::LibraryLocation, relative: &str, segments: &[(usize, u8)]) {
            let file = Self::overview(location, relative);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, two_ex(&low(segments))).unwrap();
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

    #[test]
    fn a_sort_by_the_preview_column_reads_the_overviews_and_orders_by_build_up() {
        let fixture = Fixture::new();
        let state = fixture.launch();
        // No drop, the longest build-up, the shorter one, none, then the
        // tracks that are not analysed: no file, and a path that leaves the
        // share root. Ascending is the same order reversed.
        assert_eq!(sorted(&state, true), vec![2, 0, 4, 1, 5, 3]);
        assert_eq!(sorted(&state, false), vec![3, 5, 1, 4, 0, 2]);

        let library = state.library().unwrap();
        let row = |index: usize| library.row_of(&rbl_db::fixture::track_id(index));
        let rows: Vec<_> = (0..6).map(row).chain([None]).collect();
        assert_eq!(
            state.buildup_of(&library, &rows),
            [at(602), at(0), Buildup::NoDrop, Buildup::NotAnalysed, at(199), Buildup::NotAnalysed, Buildup::NotAnalysed],
            "a page reads what the sort read",
        );
    }

    #[test]
    fn a_row_carries_where_its_drop_is() {
        let fixture = Fixture::new();
        let state = fixture.launch();
        let library = state.library().unwrap();
        let tracks: Vec<u32> = (0..4).map(|index| library.row_of(&rbl_db::fixture::track_id(index)).unwrap()).collect();
        let mut rows = crate::state::rows_to_dto(&library, &tracks, 0);
        // A loose file from the Explorer, which the library does not hold.
        rows[3].id = "file:/music/loose.mp3".to_owned();
        crate::commands::enrich_drop_at(&state, &mut rows).unwrap();
        let drop_at = |row: usize| rows[row].extra.as_ref().unwrap()["dropAt"].clone();
        assert_eq!(drop_at(0), serde_json::json!(602.0 / 1200.0));
        assert_eq!(drop_at(1), serde_json::json!(0.0));
        assert_eq!(drop_at(2), serde_json::Value::Null, "no drop");
        assert_eq!(drop_at(3), serde_json::Value::Null, "not a library track");
        assert!(library.buildup().is_none(), "a page does not read the whole library");
        state.buildup.save();
        assert_eq!(Store::new(fixture.backups.join(FILE)).with_entries(|entries, _| entries.len()), 3);
    }

    #[test]
    fn the_first_sort_after_a_start_uses_what_was_kept() {
        let fixture = Fixture::new();
        assert_eq!(sorted(&fixture.launch(), true), vec![2, 0, 4, 1, 5, 3]);

        // Track 1's file now holds a long build-up under its old date and
        // size, and track 0's is analysed again as full strength.
        let one = Fixture::overview(&fixture.location, "/PIONEER/USBANLZ/001/ANLZ0000.DAT");
        write_dated(&one, &two_ex(&low(LONG)), modified(&one));
        let zero = Fixture::overview(&fixture.location, "/PIONEER/USBANLZ/000/ANLZ0000.DAT");
        write_dated(&zero, &two_ex(&low(FULL)), modified(&zero) + Duration::from_secs(5));

        let state = fixture.launch();
        // Track 1 keeps its outcome, which only the store can still hold;
        // track 0 is read again and ties with it, in row order.
        assert_eq!(sorted(&state, false), vec![3, 5, 0, 1, 4, 2]);
        let library = state.library().unwrap();
        let row = |index: usize| library.row_of(&rbl_db::fixture::track_id(index));
        assert_eq!(state.buildup_of(&library, &[row(0), row(1)]), [at(0), at(0)]);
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
        assert_eq!(state.buildup_of(&old, &[Some(0)]), [Buildup::NotAnalysed]);
    }
}
