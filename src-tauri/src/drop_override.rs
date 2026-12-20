//! Drop corrections: the user's word on whether a track has a drop and when,
//! over what the build-up rule made of it.
//!
//! The rule ([`rbl_index::Buildup`]) is right for most tracks and wrong for a
//! few; the information panel lets the user say so, and the Preview column
//! sorts by the correction before the rule's outcome
//! ([`rbl_index::Library::set_drop_overrides`]). A correction is either "no
//! drop" or a drop time in tenths of a second.
//!
//! They live in a file of the app's own ([`Store`]), beside the build-up
//! store and the Last played log and by the same rule ([`default_path`]); the
//! rekordbox database is never written. The file holds the user's work, not a
//! cache, so it is written whole and atomically on every change; a file that
//! is missing, damaged or from another version reads as no corrections and is
//! never an error.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use rbl_index::{Buildup, DropOverride, Library, Row};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::blocking;
use crate::error::{AppError, AppResult, ErrorKind};
use crate::state::AppState;

/// The store's file name.
pub const FILE: &str = "drop-overrides.json";

/// What the file holds: this format. A file with another number is ignored.
// ponytail: a newer app's file is read as empty and replaced by the next
// change here. If versions ever have to coexist, keep an unknown version
// untouched and keep the corrections in memory only.
const VERSION: u32 = 1;

const COLLECTION_ONLY: &str = "Drops can only be corrected for tracks in the collection.";

/// Where the installed app keeps the store: beside the Last played log and
/// by the same rule ([`crate::last_played::default_path`]), so a run that
/// names its own state folder never reads or writes the installed app's
/// file.
pub fn default_path() -> PathBuf {
    crate::last_played::default_path().with_file_name(FILE)
}

/// One correction, in the file and on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Override {
    /// Whether the track has a drop.
    pub has_drop: bool,
    /// Where it is, in tenths of a second; only with a drop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenths: Option<u32>,
}

impl Override {
    /// The correction as the file may be trusted to say it: no time without
    /// a drop, and none that has a drop without one.
    fn sound(self) -> Option<Self> {
        match (self.has_drop, self.tenths) {
            (false, _) => Some(Self { has_drop: false, tenths: None }),
            (true, Some(_)) => Some(self),
            (true, None) => None,
        }
    }

    fn to_index(self) -> DropOverride {
        match self.tenths {
            Some(tenths) if self.has_drop => DropOverride::At { tenths },
            _ => DropOverride::NoDrop,
        }
    }
}

/// The corrections of one library, by track id.
type ByTrack = BTreeMap<String, Override>;

/// The file's content. Track ids are only unique within one library:
/// `by_db` is keyed by the library's `DBID`, which stays with it when it
/// moves, and `by_path` by its `master.db`, for a library without one, as
/// the Last played log keys its plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Content {
    version: u32,
    #[serde(default)]
    by_db: BTreeMap<String, ByTrack>,
    #[serde(default)]
    by_path: BTreeMap<String, ByTrack>,
}

impl Content {
    fn empty() -> Self {
        Self { version: VERSION, by_db: BTreeMap::new(), by_path: BTreeMap::new() }
    }
}

/// The file as it is parsed: every entry is checked on its own, so one bad
/// entry costs only itself.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    version: u32,
    #[serde(default)]
    by_db: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    #[serde(default)]
    by_path: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
}

/// The entries of `sections` that are corrections; `skipped` counts the rest.
fn lenient(sections: BTreeMap<String, BTreeMap<String, serde_json::Value>>, skipped: &mut usize) -> BTreeMap<String, ByTrack> {
    sections
        .into_iter()
        .map(|(key, tracks)| {
            let mut kept = ByTrack::new();
            for (track, value) in tracks {
                match serde_json::from_value::<Override>(value) {
                    Ok(correction) => {
                        kept.insert(track, correction);
                    }
                    Err(_) => *skipped += 1,
                }
            }
            (key, kept)
        })
        .collect()
}

/// Copies a file that cannot be used to `<name>.bak`, once, before the next
/// change replaces it.
fn keep_copy(path: &Path) {
    let Some(name) = path.file_name() else { return };
    let mut name = name.to_os_string();
    name.push(".bak");
    let copy = path.with_file_name(name);
    if copy.exists() {
        return;
    }
    if let Err(e) = std::fs::copy(path, &copy) {
        tracing::warn!(error = %e, path = %path.display(), "the unusable drop corrections file could not be copied aside");
    }
}

/// The content of the file at `path`; none when there is no usable file,
/// which is then copied aside. An entry that is not a correction is skipped
/// and the rest are kept. An error only when the file exists and cannot be
/// read.
fn read(path: &Path) -> std::io::Result<Content> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Content::empty()),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice::<Raw>(&bytes) {
        Ok(raw) if raw.version == VERSION => {
            let mut skipped = 0_usize;
            let by_db = lenient(raw.by_db, &mut skipped);
            let by_path = lenient(raw.by_path, &mut skipped);
            if skipped > 0 {
                tracing::warn!(skipped, path = %path.display(), "entries of the drop corrections file were skipped");
            }
            Ok(Content { version: VERSION, by_db, by_path })
        }
        Ok(raw) => {
            tracing::info!(version = raw.version, "the drop corrections file is from another version; ignoring it");
            keep_copy(path);
            Ok(Content::empty())
        }
        Err(e) => {
            tracing::warn!(error = %e, path = %path.display(), "the drop corrections file is damaged; ignoring it");
            keep_copy(path);
            Ok(Content::empty())
        }
    }
}

/// Every sound correction of the library at `master` whose `DBID` is `db_id`
/// (0 for none), by track id: those stored with its id, and those stored
/// without one under its path.
fn merged(content: &Content, master: &Path, db_id: u64) -> HashMap<u64, Override> {
    let by_db = if db_id == 0 { None } else { content.by_db.get(&db_id.to_string()) };
    let by_path = content.by_path.get(&*master.to_string_lossy());
    by_db
        .into_iter()
        .chain(by_path)
        .flatten()
        .filter_map(|(track, &value)| Some((track.parse::<u64>().ok()?, value.sound()?)))
        .collect()
}

/// What the store holds in memory.
struct Cache {
    content: Content,
    /// Whether `content` is what the file said. `false` when the file exists
    /// and could not be read: it is then never written over, and read again
    /// on the next use.
    loaded: bool,
    /// Whether `content` holds something the file does not.
    dirty: bool,
    /// The changes made while the file could not be read, to be made again
    /// on what it says once it can.
    held: Vec<Held>,
}

/// One change made while the file could not be read.
struct Held {
    master: PathBuf,
    db_id: u64,
    track: u64,
    value: Option<Override>,
}

/// Stores `value` for `track` in `content`, or with `None` removes it.
fn change(content: &mut Content, master: &Path, db_id: u64, track: u64, value: Option<Override>) {
    let key = track.to_string();
    // A correction stored before the library had an id is replaced or
    // removed with the one stored since.
    if db_id != 0 {
        if let Some(old) = content.by_path.get_mut(&*master.to_string_lossy()) {
            old.remove(&key);
        }
    }
    let section = if db_id == 0 {
        content.by_path.entry(master.to_string_lossy().into_owned()).or_default()
    } else {
        content.by_db.entry(db_id.to_string()).or_default()
    };
    match value {
        Some(value) => {
            section.insert(key, value);
        }
        None => {
            section.remove(&key);
        }
    }
    content.by_db.retain(|_, tracks| !tracks.is_empty());
    content.by_path.retain(|_, tracks| !tracks.is_empty());
}

/// The corrections kept between runs, read on first use.
pub struct Store {
    path: PathBuf,
    /// `None` until the file has been read.
    cache: Mutex<Option<Cache>>,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Self { path, cache: Mutex::new(None) }
    }

    /// Runs `f` on the cache, reading the file first if it was not yet or
    /// could not be. A file that cannot be read is not taken for an empty
    /// one: `f` gets an empty, unloaded cache that holds what is set in the
    /// meantime, and the next use reads again.
    fn with<T>(&self, f: impl FnOnce(&mut Cache) -> T) -> T {
        let mut cached = self.cache.lock();
        if cached.as_ref().is_none_or(|cache| !cache.loaded) {
            match read(&self.path) {
                Ok(mut content) => {
                    // What was changed while the file could not be read
                    // goes over what it says, and is written once.
                    let held = cached.take().map(|cache| cache.held).unwrap_or_default();
                    let dirty = !held.is_empty();
                    for Held { master, db_id, track, value } in held {
                        change(&mut content, &master, db_id, track, value);
                    }
                    let mut cache = Cache { content, loaded: true, dirty, held: Vec::new() };
                    if dirty {
                        self.persist(&mut cache);
                    }
                    *cached = Some(cache);
                }
                Err(e) => {
                    tracing::warn!(error = %e, path = %self.path.display(), "the drop corrections file could not be read; trying again later");
                    if cached.is_none() {
                        *cached = Some(Cache { content: Content::empty(), loaded: false, dirty: false, held: Vec::new() });
                    }
                }
            }
        }
        match cached.as_mut() {
            Some(cache) => f(cache),
            None => f(&mut Cache { content: Content::empty(), loaded: false, dirty: false, held: Vec::new() }),
        }
    }

    /// Every correction of the library at `master`, as the index takes them.
    pub fn corrections(&self, master: &Path, db_id: u64) -> HashMap<u64, DropOverride> {
        self.with(|cache| {
            merged(&cache.content, master, db_id).into_iter().map(|(track, value)| (track, value.to_index())).collect()
        })
    }

    /// One track's correction.
    pub fn get(&self, master: &Path, db_id: u64, track: u64) -> Option<Override> {
        self.with(|cache| merged(&cache.content, master, db_id).get(&track).copied())
    }

    /// Stores `value` for `track`, or with `None` removes its correction, and
    /// writes the file. Whether the file was written: a correction that
    /// could not be saved holds until the app closes, and the next change
    /// writes it again. A file that could not be read is never written over.
    pub fn set(&self, master: &Path, db_id: u64, track: u64, value: Option<Override>) -> bool {
        self.with(|cache| {
            change(&mut cache.content, master, db_id, track, value);
            if !cache.loaded {
                cache.held.push(Held { master: master.to_path_buf(), db_id, track, value });
            }
            cache.dirty = true;
            self.persist(cache)
        })
    }

    /// Whether the file holds every correction: it was read, and nothing is
    /// waiting to be written.
    pub fn is_saved(&self) -> bool {
        self.with(|cache| cache.loaded && !cache.dirty)
    }

    /// Writes what the file does not hold yet, if anything. Whether the file
    /// holds every correction afterwards.
    pub fn save_pending(&self) -> bool {
        self.with(|cache| if cache.dirty { self.persist(cache) } else { true })
    }

    fn persist(&self, cache: &mut Cache) -> bool {
        if !cache.loaded {
            tracing::warn!(path = %self.path.display(), "a drop correction was not saved, so as not to write over a file that could not be read; it holds until the app closes");
            return false;
        }
        match self.write(&cache.content) {
            Ok(()) => {
                cache.dirty = false;
                true
            }
            Err(e) => {
                tracing::warn!(error = %e, path = %self.path.display(), "a drop correction could not be saved; it holds until the app closes");
                false
            }
        }
    }

    /// Replaces the file whole ([`crate::durable::write`]), so a crash leaves
    /// the old one or the new one and never part of one.
    fn write(&self, content: &Content) -> std::io::Result<()> {
        let bytes = serde_json::to_vec(content).map_err(std::io::Error::from)?;
        if let Some(dir) = self.path.parent() {
            crate::durable::create_dir_all(dir)?;
        }
        crate::durable::write(&self.path, &bytes)
    }
}

// ----------------------------------------------------------------- the wire

/// Why a track cannot be corrected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UnsupportedReason {
    /// A loose file in the Explorer.
    LooseFile,
    /// An id that is not a track of the open library.
    NotInLibrary,
    /// The library holds no length for it, so no share of it can be computed.
    NoLength,
}

/// What the rule made of the track, as the panel shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum AutoDrop {
    NotAnalysed,
    NoDrop,
    /// The drop, in tenths of a second: its share of the length, rounded.
    Drop { tenths: u32 },
}

impl AutoDrop {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a drop's percent is never negative, and the cast saturates"
    )]
    fn of(outcome: Buildup, length_tenths: u32) -> Self {
        match outcome {
            Buildup::NotAnalysed => Self::NotAnalysed,
            Buildup::NoDrop { .. } => Self::NoDrop,
            Buildup::Drop { percent, .. } => {
                let tenths = (percent / 100.0 * f64::from(length_tenths)).round() as u32;
                Self::Drop { tenths: tenths.min(length_tenths) }
            }
        }
    }
}

/// One track's drop for the information panel.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackDropDto {
    /// `false`: the panel shows its elements disabled, with the text for
    /// `reason`.
    pub supported: bool,
    /// Set only when `supported` is `false`.
    pub reason: Option<UnsupportedReason>,
    /// The track's length in tenths of a second, the upper bound of a valid
    /// time; 0 when unsupported.
    pub length_tenths: u32,
    pub auto: AutoDrop,
    /// The user's correction, or none.
    #[serde(rename = "override")]
    pub correction: Option<Override>,
    /// `false` when the file could not be written: the change holds until
    /// the app closes.
    pub saved: bool,
    /// The library generation after the call.
    pub generation: u32,
}

/// A track a correction can be stored for.
struct Supported {
    id: u64,
    row: Row,
    length_sec: u32,
}

impl Supported {
    fn length_tenths(&self) -> u32 {
        self.length_sec.saturating_mul(10)
    }
}

/// The track `track` names in `library`, or why it cannot be corrected.
fn classify(library: &Library, track: &str) -> Result<Supported, UnsupportedReason> {
    if track.starts_with("file:") {
        return Err(UnsupportedReason::LooseFile);
    }
    let row = library.row_of(track).ok_or(UnsupportedReason::NotInLibrary)?;
    let id = library.ids.get(row as usize).copied().ok_or(UnsupportedReason::NotInLibrary)?;
    let length_sec = library.length_sec.get(row as usize).copied().unwrap_or(0);
    if length_sec == 0 {
        return Err(UnsupportedReason::NoLength);
    }
    Ok(Supported { id, row, length_sec })
}

fn unsupported_error(reason: UnsupportedReason) -> AppError {
    match reason {
        UnsupportedReason::LooseFile => AppError::new(ErrorKind::Malformed, COLLECTION_ONLY),
        UnsupportedReason::NotInLibrary => AppError::new(ErrorKind::NotFound, COLLECTION_ONLY),
        UnsupportedReason::NoLength => {
            AppError::new(ErrorKind::Malformed, "This track has no length, so a drop time cannot be set.")
        }
    }
}

/// The correction a request asks for, or why it is refused: a time only with
/// a drop and needed with one, from the start of the track to its end.
fn validate(has_drop: bool, tenths: Option<i64>, length_tenths: u32) -> AppResult<Override> {
    let malformed = |message: &str| AppError::new(ErrorKind::Malformed, message);
    match (has_drop, tenths) {
        (false, None) => Ok(Override { has_drop: false, tenths: None }),
        (false, Some(_)) => Err(malformed("No time is stored when the track has no drop.")),
        (true, None) => Err(malformed("A drop time is needed when the track has a drop.")),
        (true, Some(tenths)) if tenths < 0 => Err(malformed("The drop time is before the start of the track.")),
        (true, Some(tenths)) => match u32::try_from(tenths).ok().filter(|&tenths| tenths <= length_tenths) {
            Some(tenths) => Ok(Override { has_drop: true, tenths: Some(tenths) }),
            None => Err(malformed("The drop time is beyond the end of the track.")),
        },
    }
}

/// One track's drop as the panel shows it, from `library`, which must be the
/// open library's current index.
fn describe(
    state: &AppState, library: &Arc<Library>, track: &str, saved: bool, generation: u32,
) -> AppResult<TrackDropDto> {
    let supported = match classify(library, track) {
        Ok(supported) => supported,
        Err(reason) => {
            return Ok(TrackDropDto {
                supported: false,
                reason: Some(reason),
                length_tenths: 0,
                auto: AutoDrop::NotAnalysed,
                correction: None,
                saved,
                generation,
            });
        }
    };
    let master = state.location()?.master_db;
    let db_id = state.last_played.db_id_of(&master);
    let length_tenths = supported.length_tenths();
    Ok(TrackDropDto {
        supported: true,
        reason: None,
        length_tenths,
        auto: AutoDrop::of(state.computed_buildup(library, supported.row), length_tenths),
        // A time kept from before the track's length changed is shown at the end.
        correction: state
            .drop_overrides
            .get(&master, db_id, supported.id)
            .map(|stored| Override { tenths: stored.tenths.map(|tenths| tenths.min(length_tenths)), ..stored }),
        saved,
        generation,
    })
}

#[derive(Debug, Clone, Copy)]
enum Change {
    Set { has_drop: bool, tenths: Option<i64> },
    Reset,
}

/// Applies one change. The track's drop afterwards, and whether a new index
/// was published, which the window has to be told of.
fn apply(state: &AppState, track: &str, change: Change) -> AppResult<(TrackDropDto, bool)> {
    let library = state.library()?;
    let supported = classify(&library, track).map_err(unsupported_error)?;
    let value = match change {
        Change::Reset => None,
        Change::Set { has_drop, tenths } => Some(validate(has_drop, tenths, supported.length_tenths())?),
    };
    let (saved, published) = state.set_drop_override(supported.id, value)?;
    // The index the change published, not the one it was made against.
    let library = state.library()?;
    let generation = published.unwrap_or_else(|| state.summary().3);
    Ok((describe(state, &library, track, saved, generation)?, published.is_some()))
}

async fn run_change<R: tauri::Runtime>(
    app: tauri::AppHandle<R>, state: State<'_, Arc<AppState>>, name: &'static str, track: String, change: Change,
) -> AppResult<TrackDropDto> {
    let state = Arc::clone(&state);
    let (dto, published) = blocking(name, move || apply(&state, &track, change)).await?;
    if published {
        let _ = tauri::Emitter::emit(&app, "library:changed", dto.generation);
    }
    Ok(dto)
}

/// What `track_drop` answers: the track's drop as it is now, `saved` being
/// whether the file holds every correction.
fn read_drop(state: &AppState, track: &str) -> AppResult<TrackDropDto> {
    let library = state.library()?;
    describe(state, &library, track, state.drop_overrides.is_saved(), state.summary().3)
}

/// One track's drop: what the rule made of it and the user's correction.
/// Never an error for a track that cannot be corrected; it says so.
#[tauri::command]
pub async fn track_drop(state: State<'_, Arc<AppState>>, track: String) -> AppResult<TrackDropDto> {
    let state = Arc::clone(&state);
    blocking("track_drop", move || read_drop(&state, &track)).await
}

/// Corrects a track's drop: none, or at `tenths` tenths of a second.
#[tauri::command]
pub async fn set_track_drop<R: tauri::Runtime>(
    app: tauri::AppHandle<R>, state: State<'_, Arc<AppState>>, track: String, has_drop: bool, tenths: Option<i64>,
) -> AppResult<TrackDropDto> {
    run_change(app, state, "set_track_drop", track, Change::Set { has_drop, tenths }).await
}

/// Removes a track's correction, so the rule's outcome shows again.
#[tauri::command]
pub async fn reset_track_drop<R: tauri::Runtime>(
    app: tauri::AppHandle<R>, state: State<'_, Arc<AppState>>, track: String,
) -> AppResult<TrackDropDto> {
    run_change(app, state, "reset_track_drop", track, Change::Reset).await
}

#[cfg(test)]
#[allow(clippy::pedantic, clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    const MASTER: &str = "/libraries/one/master.db";
    const NO_DROP: Override = Override { has_drop: false, tenths: None };

    fn at(tenths: u32) -> Override {
        Override { has_drop: true, tenths: Some(tenths) }
    }

    fn master() -> &'static Path {
        Path::new(MASTER)
    }

    #[test]
    fn the_store_round_trips_corrections_by_dbid_and_by_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state").join(FILE);
        let other = Path::new("/libraries/two/master.db");
        let store = Store::new(path.clone());
        assert!(store.set(master(), 11, 7, Some(NO_DROP)));
        assert!(store.set(master(), 11, 8, Some(at(1_234))));
        assert!(store.set(other, 0, 9, Some(at(50))));

        let again = Store::new(path.clone());
        assert_eq!(
            again.corrections(master(), 11),
            HashMap::from([(7, DropOverride::NoDrop), (8, DropOverride::At { tenths: 1_234 })]),
        );
        assert_eq!(again.get(master(), 11, 8), Some(at(1_234)));
        assert_eq!(again.get(master(), 11, 7), Some(NO_DROP));
        assert_eq!(again.get(master(), 11, 9), None, "another library's track");
        assert_eq!(again.get(other, 0, 9), Some(at(50)), "a library without a DBID is known by its path");
        assert_eq!(again.get(master(), 22, 8), None, "another DBID");

        let file: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(file["version"], 1);
        assert_eq!(file["byDb"]["11"]["8"], serde_json::json!({ "hasDrop": true, "tenths": 1_234 }));
        assert_eq!(file["byDb"]["11"]["7"], serde_json::json!({ "hasDrop": false }));

        // Removing a correction removes it for good, and leaves no empty section.
        assert!(again.set(master(), 11, 7, None));
        assert!(again.set(master(), 11, 8, None));
        let last = Store::new(path.clone());
        assert!(last.corrections(master(), 11).is_empty());
        let file: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(file["byDb"].as_object().unwrap().is_empty());
    }

    #[test]
    fn a_damaged_or_foreign_file_reads_as_no_corrections_and_the_next_change_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let foreign = [
            &b"not json at all {"[..],
            &b""[..],
            &b"[1, 2]"[..],
            &b"{\"hello\": 1}"[..],
            &b"{\"version\": 2, \"byDb\": {\"11\": {\"7\": {\"hasDrop\": false}}}}"[..],
            &b"{\"version\": 1, \"byDb\": {\"11\": {\"7\": {\"hasDrop\": \"yes\"}}}}"[..],
        ];
        for bytes in foreign {
            std::fs::write(&path, bytes).unwrap();
            let store = Store::new(path.clone());
            assert!(store.corrections(master(), 11).is_empty(), "{}", String::from_utf8_lossy(bytes));
        }
        // The first file that could not be used was copied aside, once.
        assert_eq!(std::fs::read(dir.path().join(format!("{FILE}.bak"))).unwrap(), b"not json at all {");
        // The next change writes a good file over it.
        let store = Store::new(path.clone());
        assert!(store.set(master(), 11, 7, Some(at(10))));
        assert_eq!(Store::new(path).get(master(), 11, 7), Some(at(10)));
    }

    #[test]
    fn entries_that_cannot_be_trusted_are_skipped_and_the_rest_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        // A drop without a time, a track id that is not a number, a time kept
        // with "no drop", an entry of the wrong type, and one good entry.
        std::fs::write(
            &path,
            br#"{"version":1,"byDb":{"11":{"1":{"hasDrop":true},"x":{"hasDrop":false},"2":{"hasDrop":false,"tenths":40},"3":{"hasDrop":true,"tenths":40},"4":{"hasDrop":"yes"},"5":7}}}"#,
        )
        .unwrap();
        let store = Store::new(path.clone());
        // A change keeps the entries that were good: only the bad ones go.
        assert!(store.set(master(), 11, 9, Some(at(1))));
        let store = Store::new(path.clone());
        assert_eq!(store.get(master(), 11, 9), Some(at(1)));
        assert!(!dir.path().join(format!("{FILE}.bak")).exists(), "a file that parses is not copied aside");
        assert_eq!(store.get(master(), 11, 1), None);
        assert_eq!(store.get(master(), 11, 2), Some(NO_DROP));
        assert_eq!(store.get(master(), 11, 3), Some(at(40)));
        assert_eq!(store.corrections(master(), 11).len(), 3, "entries 2 and 3, and the one just set");
    }

    #[test]
    fn a_correction_stored_without_a_dbid_is_found_once_the_library_has_one_and_replaced_by_the_newer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let store = Store::new(path.clone());
        assert!(store.set(master(), 0, 5, Some(at(100))));
        assert_eq!(store.get(master(), 11, 5), Some(at(100)), "found by its path");
        assert!(store.set(master(), 11, 5, Some(at(200))));
        assert_eq!(store.get(master(), 11, 5), Some(at(200)));
        assert_eq!(store.get(master(), 0, 5), None, "the one by path is gone");
        assert!(store.set(master(), 11, 5, None));
        assert_eq!(Store::new(path).get(master(), 11, 5), None);
    }

    #[test]
    fn a_correction_the_disk_refuses_still_holds_until_the_app_closes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let store = Store::new(path.clone());
        assert_eq!(store.get(master(), 11, 5), None);
        // A folder where the file should be: every write fails.
        std::fs::create_dir_all(&path).unwrap();
        assert!(!store.set(master(), 11, 5, Some(at(100))));
        assert_eq!(store.get(master(), 11, 5), Some(at(100)));
        // Once the disk takes it, the next change writes everything.
        std::fs::remove_dir(&path).unwrap();
        assert!(store.set(master(), 11, 6, Some(NO_DROP)));
        let again = Store::new(path);
        assert_eq!(again.get(master(), 11, 5), Some(at(100)));
        assert_eq!(again.get(master(), 11, 6), Some(NO_DROP));
    }

    #[test]
    fn an_unreadable_file_is_read_again_later() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let store = Store::new(path.clone());
        // A folder where the file should be: it cannot be read.
        std::fs::create_dir_all(&path).unwrap();
        assert!(store.corrections(master(), 11).is_empty());
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, br#"{"version":1,"byDb":{"11":{"4":{"hasDrop":false}}}}"#).unwrap();
        assert_eq!(store.get(master(), 11, 4), Some(NO_DROP), "the failed read was not kept as an empty file");
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let store = Store::new(path.clone());
        // A folder where the file should be: it cannot be read.
        std::fs::create_dir_all(&path).unwrap();
        assert!(!store.set(master(), 11, 5, Some(at(100))), "not saved");
        assert_eq!(store.get(master(), 11, 5), Some(at(100)), "but held");
        assert!(path.is_dir(), "the original was left alone");
        assert!(!store.save_pending());
    }

    #[test]
    fn a_change_held_while_the_file_was_unreadable_is_kept_once_it_can_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let store = Store::new(path.clone());
        // A folder where the file should be: it cannot be read.
        std::fs::create_dir_all(&path).unwrap();
        assert!(!store.set(master(), 11, 5, Some(at(100))));
        assert!(!store.set(master(), 11, 6, None), "a removal is held too");
        // The file turns up, with an older correction of 5, one of 6 and one of 7.
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, br#"{"version":1,"byDb":{"11":{"5":{"hasDrop":false},"6":{"hasDrop":false},"7":{"hasDrop":false}}}}"#).unwrap();
        assert_eq!(store.get(master(), 11, 5), Some(at(100)), "the held change wins");
        assert_eq!(store.get(master(), 11, 6), None, "the held removal wins");
        assert_eq!(store.get(master(), 11, 7), Some(NO_DROP), "the rest of the file is kept");
        // And it was written once the file could be read.
        let again = Store::new(path);
        assert_eq!(again.get(master(), 11, 5), Some(at(100)));
        assert_eq!(again.get(master(), 11, 6), None);
        assert_eq!(again.get(master(), 11, 7), Some(NO_DROP));
    }

    #[test]
    fn a_failed_write_is_tried_again_by_save_pending() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let store = Store::new(path.clone());
        assert!(store.save_pending(), "nothing to save");
        assert_eq!(store.get(master(), 11, 5), None);
        std::fs::create_dir_all(&path).unwrap();
        assert!(!store.set(master(), 11, 5, Some(at(100))));
        assert!(!store.save_pending());
        std::fs::remove_dir(&path).unwrap();
        assert!(store.save_pending());
        assert_eq!(Store::new(path).get(master(), 11, 5), Some(at(100)));
    }

    #[test]
    fn a_time_is_valid_from_zero_to_the_length_and_only_with_a_drop() {
        assert_eq!(validate(true, Some(0), 3_000).unwrap(), at(0));
        assert_eq!(validate(true, Some(3_000), 3_000).unwrap(), at(3_000), "the length itself is the last drop position");
        assert_eq!(validate(false, None, 3_000).unwrap(), NO_DROP);
        let refused = |has_drop, tenths, length| validate(has_drop, tenths, length).unwrap_err();
        assert_eq!(refused(true, Some(3_001), 3_000).message, "The drop time is beyond the end of the track.");
        assert_eq!(refused(true, Some(i64::MAX), 3_000).kind, ErrorKind::Malformed);
        assert_eq!(refused(true, Some(-1), 3_000).message, "The drop time is before the start of the track.");
        assert_eq!(refused(true, None, 3_000).message, "A drop time is needed when the track has a drop.");
        assert_eq!(refused(false, Some(5), 3_000).message, "No time is stored when the track has no drop.");
        assert_eq!(refused(true, Some(1), 0).kind, ErrorKind::Malformed, "a length of 0 leaves no valid time but 0");
    }

    #[test]
    fn the_rules_percent_is_shown_as_tenths_of_the_length() {
        // 150 of 200 seconds.
        assert_eq!(AutoDrop::of(Buildup::Drop { percent: 75.0, before: 0.2 }, 2_000), AutoDrop::Drop { tenths: 1_500 });
        assert_eq!(AutoDrop::of(Buildup::Drop { percent: 0.0, before: 0.0 }, 2_000), AutoDrop::Drop { tenths: 0 });
        assert_eq!(AutoDrop::of(Buildup::Drop { percent: 99.95, before: 0.0 }, 2_000), AutoDrop::Drop { tenths: 1_999 });
        // A percent past the end, which a damaged store could hold, stops at the length.
        assert_eq!(AutoDrop::of(Buildup::Drop { percent: 150.0, before: 0.0 }, 2_000), AutoDrop::Drop { tenths: 2_000 });
        assert_eq!(AutoDrop::of(Buildup::NoDrop { calm: 0.3 }, 2_000), AutoDrop::NoDrop);
        assert_eq!(AutoDrop::of(Buildup::NotAnalysed, 2_000), AutoDrop::NotAnalysed);
    }

    #[test]
    fn tracks_that_cannot_be_corrected_say_why() {
        let tracks = [
            rbl_index::testing::TestTrack { id: 1, length_sec: 200, ..Default::default() },
            rbl_index::testing::TestTrack { id: 2, length_sec: 0, ..Default::default() },
        ];
        let library = rbl_index::testing::library_from(&tracks);
        let ok = classify(&library, "1").unwrap();
        assert_eq!((ok.id, ok.row, ok.length_tenths()), (1, 0, 2_000));
        assert_eq!(classify(&library, "2").err(), Some(UnsupportedReason::NoLength));
        assert_eq!(classify(&library, "3").err(), Some(UnsupportedReason::NotInLibrary));
        assert_eq!(classify(&library, "not a number").err(), Some(UnsupportedReason::NotInLibrary));
        assert_eq!(classify(&library, "file:/x/a.mp3").err(), Some(UnsupportedReason::LooseFile));
        assert_eq!(unsupported_error(UnsupportedReason::LooseFile).kind, ErrorKind::Malformed);
        assert_eq!(unsupported_error(UnsupportedReason::NotInLibrary).kind, ErrorKind::NotFound);
        assert_eq!(unsupported_error(UnsupportedReason::NoLength).message, "This track has no length, so a drop time cannot be set.");
    }

    #[test]
    fn the_wire_shape_is_the_one_the_interface_was_built_against() {
        let dto = TrackDropDto {
            supported: true,
            reason: None,
            length_tenths: 3_000,
            auto: AutoDrop::Drop { tenths: 120 },
            correction: Some(at(900)),
            saved: true,
            generation: 4,
        };
        assert_eq!(
            serde_json::to_value(&dto).unwrap(),
            serde_json::json!({
                "supported": true,
                "reason": null,
                "lengthTenths": 3000,
                "auto": { "outcome": "drop", "tenths": 120 },
                "override": { "hasDrop": true, "tenths": 900 },
                "saved": true,
                "generation": 4,
            }),
        );
        let none = TrackDropDto {
            supported: false,
            reason: Some(UnsupportedReason::NotInLibrary),
            length_tenths: 0,
            auto: AutoDrop::NotAnalysed,
            correction: Some(NO_DROP),
            saved: false,
            generation: 1,
        };
        let value = serde_json::to_value(&none).unwrap();
        assert_eq!(value["reason"], "notInLibrary");
        assert_eq!(value["auto"], serde_json::json!({ "outcome": "notAnalysed" }));
        assert_eq!(value["override"], serde_json::json!({ "hasDrop": false }));
        assert_eq!(serde_json::to_value(AutoDrop::NoDrop).unwrap(), serde_json::json!({ "outcome": "noDrop" }));
        assert_eq!(serde_json::to_value(UnsupportedReason::LooseFile).unwrap(), "looseFile");
        assert_eq!(serde_json::to_value(UnsupportedReason::NoLength).unwrap(), "noLength");
    }

    #[test]
    fn a_correction_shows_at_once_sorts_before_the_rule_and_survives_a_reload_and_a_relaunch() {
        let dir = tempfile::tempdir().unwrap();
        let location = rbl_db::fixture::build(dir.path(), rbl_db::fixture::Shape::default()).unwrap();
        let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
        let launch = || {
            let state = AppState::with_backups(dir.path().join("backups"));
            state.set_library_from_db(rbl_index::load(&db).unwrap().0, false, 0, &db).unwrap();
            // The fixture has no analysis files: the rule reads every track as not analysed.
            state.ensure_buildup(&state.library().unwrap());
            state
        };
        let state = launch();
        let track = rbl_db::fixture::track_id(20);
        let outcome = |state: &AppState| {
            let library = state.library().unwrap();
            library.effective_buildup(library.row_of(&track).unwrap())
        };
        assert_eq!(outcome(&state), Buildup::NotAnalysed);

        let read = describe(&state, &state.library().unwrap(), &track, true, state.summary().3).unwrap();
        assert!(read.supported);
        assert_eq!(read.length_tenths, 3_000, "the fixture's tracks are 300 seconds long");
        assert_eq!((read.auto, read.correction), (AutoDrop::NotAnalysed, None));

        // A drop at 150 of 300 seconds.
        let generation = state.summary().3;
        let (set, published) = apply(&state, &track, Change::Set { has_drop: true, tenths: Some(1_500) }).unwrap();
        assert!(published && set.saved && set.generation != generation);
        assert_eq!(set.generation, state.summary().3);
        assert_eq!(set.correction, Some(at(1_500)));
        assert_eq!(set.auto, AutoDrop::NotAnalysed, "what the rule made of it is untouched");
        assert_eq!(outcome(&state), Buildup::Drop { percent: 50.0, before: 0.0 });

        // The same again changes nothing and publishes nothing.
        let (same, published) = apply(&state, &track, Change::Set { has_drop: true, tenths: Some(1_500) }).unwrap();
        assert!(!published);
        assert_eq!(same.generation, set.generation);

        // No drop at all.
        let (none, published) = apply(&state, &track, Change::Set { has_drop: false, tenths: None }).unwrap();
        assert!(published);
        assert_eq!(none.correction, Some(NO_DROP));
        assert_eq!(outcome(&state), Buildup::NoDrop { calm: 0.0 });

        // A reload reads the store again, and so does the next launch.
        state.set_library_from_db(rbl_index::load(&db).unwrap().0, false, 0, &db).unwrap();
        state.ensure_buildup(&state.library().unwrap());
        assert_eq!(outcome(&state), Buildup::NoDrop { calm: 0.0 });
        assert_eq!(outcome(&launch()), Buildup::NoDrop { calm: 0.0 });

        // Reset puts the rule's outcome back, once.
        let (reset, published) = apply(&state, &track, Change::Reset).unwrap();
        assert!(published);
        assert_eq!(reset.correction, None);
        assert_eq!(outcome(&state), Buildup::NotAnalysed);
        let (again, published) = apply(&state, &track, Change::Reset).unwrap();
        assert!(!published && again.saved);
        assert_eq!(outcome(&launch()), Buildup::NotAnalysed);
    }

    #[test]
    fn a_time_past_the_current_length_is_shown_at_the_end_and_a_snapshot_without_outcomes_reads_the_rule_itself() {
        let dir = tempfile::tempdir().unwrap();
        let location = rbl_db::fixture::build(dir.path(), rbl_db::fixture::Shape::default()).unwrap();
        let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
        let state = AppState::with_backups(dir.path().join("backups"));
        state.set_library_from_db(rbl_index::load(&db).unwrap().0, false, 0, &db).unwrap();
        let track = rbl_db::fixture::track_id(20);
        let master = db.location().master_db.clone();
        // A time stored when the track was longer than it is now.
        let db_id = state.last_played.db_id_of(&master);
        assert!(state.drop_overrides.set(&master, db_id, 10_020, Some(at(9_999))));
        let library = state.library().unwrap();
        // Nothing has sorted by the Preview column: the outcomes were not read for this snapshot.
        assert!(library.buildup().is_none());
        let shown = describe(&state, &library, &track, true, state.summary().3).unwrap();
        assert_eq!(shown.correction, Some(at(3_000)), "stopped at the length, which is 3000 tenths");
        assert_eq!(shown.auto, AutoDrop::NotAnalysed, "the rule read from the store, without the whole library");
        assert!(library.buildup().is_none(), "reading one track did not read the library");
    }

    #[test]
    fn the_panel_keeps_saying_a_correction_was_not_saved_until_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let location = rbl_db::fixture::build(dir.path(), rbl_db::fixture::Shape::default()).unwrap();
        let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
        let state = AppState::with_backups(dir.path().join("backups"));
        state.set_library_from_db(rbl_index::load(&db).unwrap().0, false, 0, &db).unwrap();
        let track = rbl_db::fixture::track_id(20);
        // Read once, then a folder where the file should be: every write fails.
        assert!(state.drop_overrides.is_saved());
        let file = dir.path().join("backups").join(FILE);
        std::fs::create_dir_all(&file).unwrap();
        let (set, _) = apply(&state, &track, Change::Set { has_drop: false, tenths: None }).unwrap();
        assert!(!set.saved);
        // What `track_drop` answers when the panel reads again.
        let read = |state: &AppState| read_drop(state, &track).unwrap();
        assert!(!read(&state).saved);
        assert_eq!(read(&state).correction, Some(NO_DROP));
        std::fs::remove_dir(&file).unwrap();
        assert!(state.drop_overrides.save_pending());
        assert!(read(&state).saved);
    }

    #[test]
    fn a_correction_can_be_set_and_reset_while_the_library_is_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let location = rbl_db::fixture::build(dir.path(), rbl_db::fixture::Shape::default()).unwrap();
        let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
        let state = AppState::with_backups(dir.path().join("backups"));
        state.set_library_from_db(rbl_index::load(&db).unwrap().0, true, 0, &db).unwrap();
        state.ensure_buildup(&state.library().unwrap());
        let track = rbl_db::fixture::track_id(20);
        let (set, published) = apply(&state, &track, Change::Set { has_drop: false, tenths: None }).unwrap();
        assert!(published && set.saved);
        let library = state.library().unwrap();
        assert_eq!(library.effective_buildup(library.row_of(&track).unwrap()), Buildup::NoDrop { calm: 0.0 });
        let (reset, published) = apply(&state, &track, Change::Reset).unwrap();
        assert!(published && reset.correction.is_none());
    }

    #[test]
    fn a_track_that_cannot_be_corrected_is_refused_and_a_bad_time_stores_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let location = rbl_db::fixture::build(dir.path(), rbl_db::fixture::Shape::default()).unwrap();
        let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
        let state = AppState::with_backups(dir.path().join("backups"));
        let track = rbl_db::fixture::track_id(20);
        assert_eq!(apply(&state, &track, Change::Reset).unwrap_err().message, "The library has not finished loading yet.");
        state.set_library_from_db(rbl_index::load(&db).unwrap().0, false, 0, &db).unwrap();
        let generation = state.summary().3;

        assert_eq!(apply(&state, "file:/x.mp3", Change::Reset).unwrap_err().kind, ErrorKind::Malformed);
        assert_eq!(apply(&state, "99999999", Change::Reset).unwrap_err().kind, ErrorKind::NotFound);
        let beyond = apply(&state, &track, Change::Set { has_drop: true, tenths: Some(3_001) }).unwrap_err();
        assert_eq!(beyond.message, "The drop time is beyond the end of the track.");
        assert!(apply(&state, &track, Change::Set { has_drop: true, tenths: None }).is_err());
        assert!(apply(&state, &track, Change::Set { has_drop: false, tenths: Some(5) }).is_err());
        assert_eq!(state.summary().3, generation, "nothing was published");
        assert!(!dir.path().join("backups").join(FILE).exists(), "nothing was written");

        // A loose file and an unknown id are described, not refused.
        let library = state.library().unwrap();
        let loose = describe(&state, &library, "file:/x.mp3", true, generation).unwrap();
        assert_eq!((loose.supported, loose.reason, loose.length_tenths), (false, Some(UnsupportedReason::LooseFile), 0));
        let unknown = describe(&state, &library, "99999999", true, generation).unwrap();
        assert_eq!(unknown.reason, Some(UnsupportedReason::NotInLibrary));
    }
}
