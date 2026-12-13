//! Traktor Pro: the collection out as an NML file or merged into Traktor's
//! own `collection.nml`, and a Traktor collection in.
//!
//! Writing into Traktor's collection is guarded: refused while Traktor runs
//! (it rewrites the file when it quits), the file is backed up first next to
//! it under `Backup/rbxtrakt`, and nothing is written when the file changed
//! while the export was built. The write itself is atomic.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::SystemTime;

use rbl_core::nml::{location::location_of, MergeReport, NmlDocument, NmlStamp, PathStyle, TrackTiming};
use rbl_index::nml_export::{NmlExportInput, NmlExportReport};
use rbl_index::Library;
use tauri::{AppHandle, Runtime, State};

use crate::commands::{announce_history, blocking, reload, write_error, wrote_outside_history};
use crate::dto::{ExportProgressDto, ImportedTrackDto, TraktorCollectionDto, TraktorExportReportDto, TraktorImportReportDto};
use crate::error::{AppError, AppResult, ErrorKind};
use crate::state::{AppState, XmlExportSnapshot};

const NOT_A_COLLECTION: &str = "That is not a Traktor collection.";

const INCOMPLETE_COLLECTION: &str = "The Traktor collection is incomplete or damaged; nothing was written.";

const OWN_COLLECTION: &str = "That is Traktor's own collection. To update it, use Write into Traktor collection… instead: it backs the file up first and keeps what Traktor holds.";

/// Rows between two progress events while the beat grids are read.
const PROGRESS_EVERY: usize = 500;

/// Traktor's own `collection.nml` in the newest version folder under
/// `Documents/Native Instruments`; `None` when there is none. Reads only.
#[tauri::command]
pub async fn traktor_default_collection() -> AppResult<Option<TraktorCollectionDto>> {
    blocking("traktor_default_collection", || {
        Ok(dirs::document_dir().and_then(|documents| newest_collection(&documents.join("Native Instruments"))))
    })
    .await
}

/// File › Export Collection for Traktor: the whole collection as a separate
/// NML file at `path`. Refused for Traktor's own collection, which only the
/// guarded write may replace.
#[tauri::command]
pub async fn export_traktor_nml<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, Arc<AppState>>,
    path: String,
) -> AppResult<TraktorExportReportDto> {
    let snapshot = state.xml_export_snapshot()?;
    let state = Arc::clone(&state);
    blocking("export_traktor_nml", move || {
        let default = dirs::document_dir()
            .and_then(|documents| newest_collection(&documents.join("Native Instruments")))
            .map(|found| PathBuf::from(found.path));
        if is_traktor_collection(Path::new(&path), default.as_deref()) {
            return Err(AppError::new(ErrorKind::Conflict, OWN_COLLECTION));
        }
        let stamp = NmlStamp::now();
        let (document, export) = build_document(&app, &state, &snapshot, &path, &stamp)?;
        write_nml_file(Path::new(&path), &document, &stamp)?;
        Ok(export_dto(export, &MergeReport::default(), None))
    })
    .await
}

/// File › Write into Traktor collection: the collection merged into the
/// Traktor `collection.nml` at `path`, after a backup of it.
#[tauri::command]
pub async fn write_traktor_collection<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, Arc<AppState>>,
    path: String,
) -> AppResult<TraktorExportReportDto> {
    let snapshot = state.xml_export_snapshot()?;
    let state = Arc::clone(&state);
    blocking("write_traktor_collection", move || {
        let stamp = NmlStamp::now();
        let written = write_into_collection(Path::new(&path), &rbl_db::is_traktor_running, &stamp, || {
            build_document(&app, &state, &snapshot, &path, &stamp)
        })?;
        Ok(export_dto(written.export, &written.merge, Some(&written.backup)))
    })
    .await
}

/// File › Import Traktor collection: what the library lacks from the
/// `collection.nml` at `path`; nothing already here is replaced.
#[tauri::command]
pub async fn import_traktor<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, Arc<AppState>>,
    path: String,
) -> AppResult<TraktorImportReportDto> {
    let state_for_reload = Arc::clone(&state);
    let writing = Arc::clone(&state);
    let progress_app = app.clone();
    let (outcome, changed) = blocking("import_traktor", move || {
        let text = std::fs::read_to_string(&path).map_err(|e| {
            AppError::new(ErrorKind::NotFound, "That file could not be read.").with_detail(e.to_string())
        })?;
        let document = NmlDocument::parse(&text).ok_or_else(|| AppError::new(ErrorKind::Malformed, NOT_A_COLLECTION))?;
        let startup = startup_volume();
        let options = rbl_db::nml::NmlImportOptions {
            style: PathStyle::native(&startup),
            offset_ms: &rbl_core::mpeg::traktor_offset_ms_at,
        };
        let mut on_progress =
            |done: usize, total: usize| emit_progress(&progress_app, &path, "writing", done, total);
        let _gate = writing.edit_gate.lock();
        // An import that stops halfway keeps the rows it wrote; the library
        // is reloaded for those too.
        let mut partial = false;
        let written = writing.write(|writer| {
            let result = rbl_db::nml::import(writer, &document, &options, &mut on_progress);
            partial = result.is_err() && writer.library().connection().total_changes() > 0;
            result
        });
        let report = match written {
            Ok(report) => report,
            Err(error) => return Ok((Err(write_error(error)), partial)),
        };
        let wrote = [
            report.imported,
            report.fields_filled,
            report.cues_added,
            report.loops_added,
            report.hot_cues_as_memory,
            report.folders_created,
            report.playlists_created,
            report.playlist_tracks_added,
        ]
        .iter()
        .any(|&n| n > 0);
        if wrote {
            wrote_outside_history(&writing, false);
        }
        Ok((Ok(import_dto(report)), wrote))
    })
    .await?;
    if changed {
        let reloaded = reload(app.clone(), Arc::clone(&state_for_reload)).await;
        announce_history(&app, &state_for_reload);
        // The import's own error wins over a failed reload.
        return outcome.and_then(|report| reloaded.map(|_| report));
    }
    outcome
}

/// The newest `Traktor <version>/collection.nml` under `native_instruments`:
/// the highest version (compared number by number), then the newest file.
/// Folders whose name after `Traktor ` is not dotted numbers are ignored.
fn newest_collection(native_instruments: &Path) -> Option<TraktorCollectionDto> {
    std::fs::read_dir(native_instruments)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let version = name.to_str()?.strip_prefix("Traktor ")?.to_owned();
            let numbers = version.split('.').map(|part| part.parse::<u32>().ok()).collect::<Option<Vec<u32>>>()?;
            let collection = entry.path().join("collection.nml");
            let modified = std::fs::metadata(&collection).ok().filter(std::fs::Metadata::is_file)?.modified().ok();
            Some((numbers, modified, collection, version))
        })
        .max_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(_, _, collection, version)| TraktorCollectionDto {
            path: collection.to_string_lossy().into_owned(),
            version,
        })
}

/// Whether `target` is Traktor's own collection: `default`, or a
/// `collection.nml` (any case) in a folder named `Traktor …`.
fn is_traktor_collection(target: &Path, default: Option<&Path>) -> bool {
    let in_version_folder = file_name(target).eq_ignore_ascii_case("collection.nml")
        && target.parent().is_some_and(|folder| file_name(folder).starts_with("Traktor "));
    let is_default = default.is_some_and(|own| {
        own == target || own.canonicalize().is_ok_and(|canonical| target.canonicalize().is_ok_and(|chosen| chosen == canonical))
    });
    in_version_folder || is_default
}

fn file_name(path: &Path) -> &str {
    path.file_name().and_then(std::ffi::OsStr::to_str).unwrap_or_default()
}

/// What a write into a Traktor collection did.
#[derive(Debug)]
struct CollectionWrite {
    export: NmlExportReport,
    merge: MergeReport,
    backup: PathBuf,
}

/// Merges what `build` gives into the Traktor collection at `path`. Refused
/// while `traktor_running`, checked again right before the write; the file is
/// backed up before anything else, and left alone when it changed meanwhile.
fn write_into_collection(
    path: &Path,
    traktor_running: &dyn Fn() -> bool,
    stamp: &NmlStamp,
    build: impl FnOnce() -> AppResult<(NmlDocument, NmlExportReport)>,
) -> AppResult<CollectionWrite> {
    let busy = || AppError::new(ErrorKind::Busy, "Quit Traktor before writing into its collection.");
    if traktor_running() {
        return Err(busy());
    }
    let before = fingerprint(path)?;
    let text = std::fs::read_to_string(path).map_err(|e| {
        AppError::new(ErrorKind::NotFound, "The Traktor collection could not be read.").with_detail(e.to_string())
    })?;
    // Checked before the backup, so a file that is not a whole Traktor
    // collection gets no backup folder next to it.
    rbl_core::nml::merge(&text, &NmlDocument::default(), stamp).map_err(|error| merge_error(&error))?;
    let backup = back_up(path)?;
    let (document, export) = build()?;
    let (merged, merge) = rbl_core::nml::merge(&text, &document, stamp).map_err(|error| merge_error(&error))?;
    if traktor_running() {
        return Err(busy());
    }
    if fingerprint(path)? != before {
        return Err(AppError::new(
            ErrorKind::Conflict,
            "The Traktor collection changed while exporting. Nothing was written; try again.",
        ));
    }
    rbl_core::durable::write(path, merged.as_bytes()).map_err(|e| {
        AppError::new(ErrorKind::Internal, "The Traktor collection could not be written.").with_detail(e.to_string())
    })?;
    Ok(CollectionWrite { export, merge, backup })
}

fn merge_error(error: &rbl_core::nml::MergeError) -> AppError {
    match error {
        rbl_core::nml::MergeError::NotACollection => AppError::new(ErrorKind::Malformed, NOT_A_COLLECTION),
        rbl_core::nml::MergeError::Incomplete => AppError::new(ErrorKind::Malformed, INCOMPLETE_COLLECTION),
    }
}

/// Length and modification time: what tells that the file changed.
fn fingerprint(path: &Path) -> AppResult<(u64, Option<SystemTime>)> {
    let metadata = std::fs::metadata(path).map_err(|e| {
        AppError::new(ErrorKind::NotFound, "The Traktor collection could not be read.").with_detail(e.to_string())
    })?;
    Ok((metadata.len(), metadata.modified().ok()))
}

/// A copy of the collection in `Backup/rbxtrakt` next to it. Not Traktor's
/// own `Backup/Collection`, which Traktor rotates.
fn back_up(collection: &Path) -> AppResult<PathBuf> {
    let failed = |e: std::io::Error| {
        AppError::new(ErrorKind::Internal, "The Traktor collection could not be backed up; nothing was written.")
            .with_detail(e.to_string())
    };
    let dir = collection.parent().unwrap_or_else(|| Path::new(".")).join("Backup").join("rbxtrakt");
    rbl_core::durable::create_dir_all(&dir).map_err(failed)?;
    let target = backup_path(&dir, &rbl_core::time::local_backup_stamp());
    rbl_core::durable::copy(collection, &target).map_err(failed)?;
    Ok(target)
}

/// `collection_<stamp>.nml` in `dir`, or `-2`, `-3`… after the stamp when
/// that is taken, so an earlier backup is never overwritten.
fn backup_path(dir: &Path, stamp: &str) -> PathBuf {
    let mut target = dir.join(format!("collection_{stamp}.nml"));
    let mut n = 2_u32;
    while target.exists() {
        target = dir.join(format!("collection_{stamp}-{n}.nml"));
        n += 1;
    }
    target
}

fn write_nml_file(path: &Path, document: &NmlDocument, stamp: &NmlStamp) -> AppResult<()> {
    rbl_core::durable::write(path, document.to_nml(stamp).as_bytes()).map_err(|e| {
        AppError::new(ErrorKind::Internal, "The Traktor collection could not be written.").with_detail(e.to_string())
    })
}

/// The collection as a Traktor document, each track's grid read from its
/// analysis file and its offset from its audio.
fn build_document<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    snapshot: &XmlExportSnapshot,
    path: &str,
    stamp: &NmlStamp,
) -> AppResult<(NmlDocument, NmlExportReport)> {
    let keys = state.xml_export_keys(snapshot).map_err(write_error)?;
    let cue_names = state.read_db(|db| rbl_db::nml_source::cue_names(db.connection())).map_err(write_error)?;
    let library: &Library = &snapshot.library;
    let startup = startup_volume();
    let style = PathStyle::native(&startup);
    let volume_ids = volume_ids(library, style);
    let total = library.len();
    let timings = read_timings(library, &snapshot.share_root, &|done| emit_progress(app, path, "reading", done, total));
    let input = NmlExportInput {
        style,
        stamp,
        keys: &keys,
        cue_names: &cue_names,
        volume_ids: &volume_ids,
        lock_grids: true,
    };
    let (document, export) = rbl_index::nml_export::export_nml(library, &input, &|row: rbl_index::Row| {
        timings.get(row as usize).cloned().unwrap_or_default()
    });
    emit_progress(app, path, "writing", total, total);
    Ok((document, export))
}

/// Every row's grid and offset, read by one worker per core over contiguous
/// runs of rows.
// ponytail: reads every analysis file on each export; cache by path and
// modification time if a large library makes that slow.
fn read_timings(library: &Library, share_root: &Path, progress: &(dyn Fn(usize) + Sync)) -> Vec<TrackTiming> {
    let mut timings = vec![TrackTiming::default(); library.len()];
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let chunk = library.len().div_ceil(workers).max(1);
    let done = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for (n, slots) in timings.chunks_mut(chunk).enumerate() {
            let done = &done;
            scope.spawn(move || {
                for (offset, slot) in slots.iter_mut().enumerate() {
                    let i = n * chunk + offset;
                    *slot = rbl_db::nml_source::read_timing(
                        share_root,
                        library.analysis_path.get(i),
                        Path::new(library.folder_path.get(i)),
                        library.file_type.get(i).copied() == Some(1),
                    );
                    let count = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if count % PROGRESS_EVERY == 0 {
                        progress(count);
                    }
                }
            });
        }
    });
    timings
}

/// `VOLUMEID` by `VOLUME` for the volumes the tracks are on: the volume
/// serial on Windows, the volume's name elsewhere. Empty when unreadable.
fn volume_ids(library: &Library, style: PathStyle<'_>) -> HashMap<String, String> {
    let mut ids = HashMap::new();
    for i in 0..library.len() {
        let Some(location) = location_of(library.folder_path.get(i), style) else { continue };
        if let Entry::Vacant(slot) = ids.entry(location.volume) {
            let id = if cfg!(windows) {
                rbl_core::file_system::volume_serial(Path::new(&format!("{}\\", slot.key()))).unwrap_or_default()
            } else {
                slot.key().clone()
            };
            slot.insert(id);
        }
    }
    ids
}

/// The name of the macOS startup disk, which Traktor names a path outside
/// `/Volumes` by: the entry under `/Volumes` that leads to `/`. Unused on
/// Windows, where the drive letter is the volume.
fn startup_volume() -> String {
    if cfg!(windows) {
        return String::new();
    }
    std::fs::read_dir("/Volumes")
        .into_iter()
        .flatten()
        .flatten()
        .find(|entry| entry.path().canonicalize().is_ok_and(|target| target == Path::new("/")))
        .map_or_else(|| "Macintosh HD".to_owned(), |entry| entry.file_name().to_string_lossy().into_owned())
}

fn emit_progress<R: Runtime>(app: &AppHandle<R>, path: &str, state: &'static str, done: usize, total: usize) {
    let _ = tauri::Emitter::emit(
        app,
        "import:progress",
        ExportProgressDto {
            path: path.to_owned(),
            state,
            done: count(done),
            total: count(total),
            ..Default::default()
        },
    );
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn export_dto(export: NmlExportReport, merge: &MergeReport, backup: Option<&Path>) -> TraktorExportReportDto {
    TraktorExportReportDto {
        tracks: count(export.tracks),
        with_grid: count(export.with_grid),
        hot_cues_as_memory: count(export.hot_cues_as_memory),
        playlists: count(export.playlists),
        skipped: export.skipped,
        tracks_added: count(merge.tracks_added),
        tracks_updated: count(merge.tracks_updated),
        playlists_added: count(merge.playlists_added),
        playlists_updated: count(merge.playlists_updated),
        backup: backup.map(|path| path.to_string_lossy().into_owned()),
    }
}

fn import_dto(report: rbl_db::nml::NmlImportReport) -> TraktorImportReportDto {
    TraktorImportReportDto {
        imported: count(report.imported),
        existing: count(report.existing),
        skipped: report.skipped,
        fields_filled: count(report.fields_filled),
        cues_added: count(report.cues_added),
        loops_added: count(report.loops_added),
        cues_already_there: count(report.cues_already_there),
        hot_cues_as_memory: count(report.hot_cues_as_memory),
        folders_created: count(report.folders_created),
        playlists_created: count(report.playlists_created),
        playlist_tracks_added: count(report.playlist_tracks_added),
        smart_lists_skipped: report.smart_lists_skipped,
        grids_not_imported: count(report.grids_not_imported),
        auto_grid_cues_skipped: count(report.auto_grid_cues_skipped),
        tracks: report.tracks.into_iter().map(|(id, title)| ImportedTrackDto { id, title }).collect(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unnecessary_wraps)]
mod tests {
    use std::cell::Cell;

    use rbl_core::nml::{NmlLocation, NmlTrack};

    use super::*;

    fn stamp() -> NmlStamp {
        NmlStamp { date: "2026/12/13".into(), time: 4000, iso: "2026-12-13T01:06:40".into() }
    }

    fn document(files: &[&str]) -> NmlDocument {
        let tracks = files
            .iter()
            .map(|&file| NmlTrack {
                location: NmlLocation {
                    volume: "D:".into(),
                    volume_id: "1a2b3c4d".into(),
                    dir: "/:Music/:".into(),
                    file: file.into(),
                },
                title: file.into(),
                ..Default::default()
            })
            .collect();
        NmlDocument { tracks, playlists: Vec::new() }
    }

    /// A Traktor collection holding `a.mp3`, in a fresh folder.
    fn collection() -> (tempfile::TempDir, PathBuf, String) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collection.nml");
        let text = document(&["a.mp3"]).to_nml(&stamp());
        std::fs::write(&path, &text).unwrap();
        (dir, path, text)
    }

    fn ours() -> AppResult<(NmlDocument, NmlExportReport)> {
        Ok((document(&["a.mp3", "b.mp3"]), NmlExportReport::default()))
    }

    fn backups(dir: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(dir.join("Backup").join("rbxtrakt"))
            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default()
    }

    #[test]
    fn the_newest_traktor_version_folder_is_chosen() {
        let root = tempfile::tempdir().unwrap();
        for name in ["Traktor 3.11.1", "Traktor 4.0.2", "Traktor 4.10.0", "Traktor Kontrol", "Traktor 4.x"] {
            let dir = root.path().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("collection.nml"), "<NML/>").unwrap();
        }
        // A newer version without a collection is passed over.
        std::fs::create_dir_all(root.path().join("Traktor 4.11.0")).unwrap();

        let found = newest_collection(root.path()).unwrap();
        assert_eq!(found.version, "4.10.0");
        assert_eq!(PathBuf::from(found.path), root.path().join("Traktor 4.10.0").join("collection.nml"));
        assert!(newest_collection(&root.path().join("missing")).is_none());
    }

    #[test]
    fn the_separate_export_refuses_traktors_own_collection() {
        let root = tempfile::tempdir().unwrap();
        let own = root.path().join("Traktor 4.2.0").join("collection.nml");
        assert!(is_traktor_collection(&own, None));
        assert!(is_traktor_collection(&root.path().join("Traktor 3.6.2").join("COLLECTION.NML"), None));
        assert!(!is_traktor_collection(&root.path().join("exports").join("collection.nml"), None));
        assert!(!is_traktor_collection(&root.path().join("Traktor 4.2.0").join("mine.nml"), None));

        let custom = root.path().join("custom").join("library.nml");
        assert!(is_traktor_collection(&custom, Some(&custom)));
        std::fs::create_dir_all(root.path().join("custom")).unwrap();
        std::fs::write(&custom, "<NML/>").unwrap();
        let same_file = root.path().join("custom").join(".").join("library.nml");
        assert!(is_traktor_collection(&same_file, Some(&custom)));
        assert!(!is_traktor_collection(&root.path().join("custom").join("other.nml"), Some(&custom)));
    }

    #[test]
    fn a_backup_name_does_not_overwrite_an_earlier_backup() {
        let dir = tempfile::tempdir().unwrap();
        let first = backup_path(dir.path(), "20261213-1200");
        assert_eq!(first, dir.path().join("collection_20261213-1200.nml"));
        std::fs::write(&first, "one").unwrap();
        let second = backup_path(dir.path(), "20261213-1200");
        assert_eq!(second, dir.path().join("collection_20261213-1200-2.nml"));
        std::fs::write(&second, "two").unwrap();
        assert_eq!(backup_path(dir.path(), "20261213-1200"), dir.path().join("collection_20261213-1200-3.nml"));
    }

    #[test]
    fn writing_into_a_collection_backs_it_up_first_and_merges_ours_in() {
        let (dir, path, original) = collection();
        let written = write_into_collection(&path, &|| false, &stamp(), || {
            // The backup is already there when the export is built.
            assert_eq!(backups(dir.path()).len(), 1);
            ours()
        })
        .unwrap();

        assert_eq!(std::fs::read_to_string(&written.backup).unwrap(), original);
        assert_eq!(written.merge.tracks_added, 1);
        let merged = NmlDocument::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let files: Vec<&str> = merged.tracks.iter().map(|track| track.location.file.as_str()).collect();
        assert_eq!(files, ["a.mp3", "b.mp3"]);
    }

    #[test]
    fn a_running_traktor_refuses_the_write_and_touches_nothing() {
        let (dir, path, original) = collection();
        let error = write_into_collection(&path, &|| true, &stamp(), ours).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Busy);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        let written = backups(dir.path());
        assert!(written.is_empty(), "no backup is made: {written:?}");
    }

    #[test]
    fn traktor_started_during_the_export_refuses_the_write() {
        let (dir, path, original) = collection();
        let checks = Cell::new(0);
        let running = || {
            checks.set(checks.get() + 1);
            checks.get() > 1
        };
        let error = write_into_collection(&path, &running, &stamp(), ours).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Busy);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        assert_eq!(backups(dir.path()).len(), 1);
    }

    #[test]
    fn a_collection_changed_during_the_export_is_not_overwritten() {
        let (_dir, path, _original) = collection();
        let error = write_into_collection(&path, &|| false, &stamp(), || {
            std::fs::write(&path, "Traktor wrote this meanwhile").unwrap();
            ours()
        })
        .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Conflict);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "Traktor wrote this meanwhile");
    }

    #[test]
    fn a_file_that_is_not_a_collection_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collection.nml");
        std::fs::write(&path, "<rss></rss>").unwrap();
        let error = write_into_collection(&path, &|| false, &stamp(), ours).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Malformed);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "<rss></rss>");
        assert!(!dir.path().join("Backup").exists());

        let missing = write_into_collection(&dir.path().join("none.nml"), &|| false, &stamp(), ours).unwrap_err();
        assert_eq!(missing.kind, ErrorKind::NotFound);
    }

    #[test]
    fn a_collection_short_of_its_entries_is_refused_as_incomplete() {
        let (dir, path, original) = collection();
        let short = original.replace("<COLLECTION ENTRIES=\"1\">", "<COLLECTION ENTRIES=\"2\">");
        assert_ne!(short, original);
        std::fs::write(&path, &short).unwrap();
        let error = write_into_collection(&path, &|| false, &stamp(), ours).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Malformed);
        assert_eq!(error.message, INCOMPLETE_COLLECTION);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), short);
        let written = backups(dir.path());
        assert!(written.is_empty(), "no backup is made: {written:?}");
    }

    #[test]
    fn a_new_entry_keeps_the_volume_id_the_collection_uses_for_its_drive() {
        let (_dir, path, _original) = collection();
        let mut ours = document(&["b.mp3"]);
        for track in &mut ours.tracks {
            track.location.volume_id = "ffffffff".into();
        }
        write_into_collection(&path, &|| false, &stamp(), || Ok((ours, NmlExportReport::default()))).unwrap();
        let merged = NmlDocument::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let ids: Vec<&str> = merged.tracks.iter().map(|track| track.location.volume_id.as_str()).collect();
        assert_eq!(ids, ["1a2b3c4d", "1a2b3c4d"]);
    }

    #[test]
    fn an_exported_file_parses_back_as_a_traktor_collection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("export.nml");
        write_nml_file(&path, &document(&["a.mp3", "b.mp3"]), &stamp()).unwrap();
        let parsed = NmlDocument::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(parsed.tracks.len(), 2);
        assert_eq!(parsed.tracks[1].location.file, "b.mp3");
    }
}
