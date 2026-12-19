//! Remove from Collection and Delete File: the tracks leave the library as
//! Remove from Collection takes them out, together with every other track
//! that is on one of their files, then the files are deleted from the disk
//! for good, not moved to the Recycle Bin or the Trash.
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use serde::Serialize;
use tauri::State;

use crate::commands::{blocking, permanent_edit, write_error, Touched};
use crate::error::AppResult;
use crate::state::AppState;

/// Shown for every file when the collection could not be read after the
/// removal: without that read nothing says a file is free to delete.
const UNCHECKED: &str = "The collection could not be read to check that no other track uses this file, so it was kept.";

/// Shown for a file kept because a track still in the collection has its path, or one with the same folded key.
const STILL_USED: &str = "A track still in the collection has this path, or one Windows may read as the same, so the file was kept.";

/// Shown for a path that is there but is no regular file.
const NOT_A_FILE: &str = "This is a folder or a link, not a regular file, so it was kept.";

/// What one call removed and what became of the files.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovedFilesDto {
    /// The library generation, as `remove_from_collection` returns it.
    pub generation: u32,
    /// Tracks taken out of the collection: the selected ones that were in
    /// it, and the other tracks that were on one of their files.
    pub removed: u32,
    /// The ids among those that the call did not name: the tracks taken
    /// along because they were on a selected track's file.
    pub extra: Vec<String>,
    /// Files deleted from the disk.
    pub deleted: Vec<String>,
    /// Files that could not be deleted.
    pub failed: Vec<FailedFileDto>,
}

/// One file that is still on the disk, and the sentence that tells the user why.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedFileDto {
    pub path: String,
    pub reason: String,
}

/// What one call takes out, settled inside the write while every file is
/// still where it was.
#[derive(Default)]
struct Removal {
    /// How many live tracks go.
    removed: u32,
    /// The ids of those the call did not name.
    extra: Vec<String>,
    /// Each distinct file of this machine the selected tracks are on, once,
    /// as the first of them spells it.
    files: Vec<String>,
}

/// A folded spelling two paths to one file on Windows have in common: case
/// is ignored and `/` reads as `\`. Elsewhere it is the path itself. Equal
/// keys do not make one file: Windows keeps some names apart that fold
/// together, so [`is_known`] decides. Alone it is only used to keep a file.
// ponytail: paths that fold differently are never taken for one file, so a
// hard link, a junction or an 8.3 short name is not recognised; ask for the
// file identity of every path if that ever has to hold.
fn same_file_key(path: &str) -> String {
    if cfg!(windows) { path.replace('/', "\\").to_lowercase() } else { path.to_owned() }
}

/// Whether `file` is one of the files in `known`, which are spellings with
/// its folded key: the same text, or failing that a spelling that opens as
/// the same file. A path that cannot be opened is the same as no other.
fn is_known(known: &[String], file: &str) -> bool {
    if known.iter().any(|spelling| spelling == file) {
        return true;
    }
    // Only a spelling unlike every known one is worth opening a file for.
    if known.is_empty() {
        return false;
    }
    let Ok(identity) = rbl_core::durable::file_identity_at(Path::new(file)) else {
        return false;
    };
    known.iter().any(|spelling| rbl_core::durable::file_identity_at(Path::new(spelling)).ok() == Some(identity))
}

/// What one call removes: the live tracks among `tracks`, every other live
/// track on the file of one of them, and those files.
///
/// Another track is taken along only through a file of this machine, an
/// absolute path, and only when it is that very file ([`is_known`]). An
/// empty or relative path or a streaming entry is no file, and the tracks
/// that share such a text have nothing in common.
fn removal(db: &rbl_db::Library, tracks: &[String]) -> Result<Removal, rbl_db::DbError> {
    let resolver = db.track_paths();
    let selected: HashSet<&str> = tracks.iter().map(String::as_str).collect();
    let live: Vec<(String, String)> =
        db.stored_paths()?.into_iter().map(|(id, stored)| (id, resolver.resolve(&stored))).collect();
    let mut plan = Removal::default();
    // The distinct files of the selected tracks, under their folded key.
    let mut wanted: HashMap<String, Vec<String>> = HashMap::new();
    for (id, file) in &live {
        if !selected.contains(id.as_str()) {
            continue;
        }
        plan.removed += 1;
        if Path::new(file).is_absolute() {
            let known = wanted.entry(same_file_key(file)).or_default();
            if !is_known(known, file) {
                known.push(file.clone());
                plan.files.push(file.clone());
            }
        }
    }
    for (id, file) in live {
        if !selected.contains(id.as_str())
            && Path::new(&file).is_absolute()
            && wanted.get(&same_file_key(&file)).is_some_and(|known| is_known(known, &file))
        {
            plan.removed += 1;
            plan.extra.push(id);
        }
    }
    Ok(plan)
}

/// The file of every track still in the collection, as [`same_file_key`]
/// folds it.
fn live_files(db: &rbl_db::Library) -> Result<HashSet<String>, rbl_db::DbError> {
    let resolver = db.track_paths();
    Ok(db.stored_paths()?.iter().map(|(_, stored)| same_file_key(&resolver.resolve(stored))).collect())
}

/// Why a file is still on the disk, as a sentence for the user.
fn why_kept(error: &std::io::Error) -> String {
    // `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`.
    if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) {
        return "The file is in use, so it could not be deleted.".to_owned();
    }
    match error.kind() {
        std::io::ErrorKind::NotFound => "The file was already gone.".to_owned(),
        std::io::ErrorKind::PermissionDenied => "Access to the file was denied.".to_owned(),
        _ => format!("The file could not be deleted: {error}"),
    }
}

/// Deletes `file` when it is a regular file. A directory stays, and so
/// does a link, whose target is not the track's own file. The error is
/// the sentence the user reads.
fn delete_regular_file(file: &Path) -> Result<(), String> {
    // Not followed, so a link is seen as a link.
    let found = std::fs::symlink_metadata(file).map_err(|e| why_kept(&e))?;
    if !found.is_file() {
        return Err(NOT_A_FILE.to_owned());
    }
    // Windows keeps a read-only file. Refused here, so that stays true
    // however the standard library deletes; the attribute is never cleared.
    if cfg!(windows) && found.permissions().readonly() {
        return Err("Access was denied: the file is read-only.".to_owned());
    }
    std::fs::remove_file(file).map_err(|e| why_kept(&e))
}

/// Deletes each of `files`, the distinct files [`removal`] listed, and
/// sorts them into the report's lists. `live` is [`live_files`] read after
/// the removal: a file whose folded key is found there is not deleted, and
/// `None`, when it could not be read, deletes nothing. Only ever calls
/// `std::fs::remove_file`, so no directory goes.
fn delete_unshared(files: Vec<String>, live: Option<&HashSet<String>>) -> RemovedFilesDto {
    let mut report = RemovedFilesDto::default();
    for file in files {
        // Nothing but a file of this machine is ever touched.
        if !Path::new(&file).is_absolute() {
            continue;
        }
        let outcome = match live.map(|live| live.contains(&same_file_key(&file))) {
            None => Err(UNCHECKED.to_owned()),
            Some(true) => Err(STILL_USED.to_owned()),
            Some(false) => delete_regular_file(Path::new(&file)),
        };
        match outcome {
            Ok(()) => report.deleted.push(file),
            Err(reason) => report.failed.push(FailedFileDto { path: file, reason }),
        }
    }
    report
}

/// Remove from Collection and Delete File: the tracks leave the library
/// and every playlist exactly as `remove_from_collection` takes them out,
/// and with them every other track in the collection that is on the file
/// of one of them. Only then is each of those files deleted for good.
/// Nothing that is not a regular file is deleted, so never a folder. A
/// file that is still on the disk afterwards is reported with the reason
/// rather than an error: the tracks are gone by then. If the removal
/// fails, no file is touched.
#[tauri::command]
pub async fn remove_from_collection_and_delete_files<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, Arc<AppState>>,
    tracks: Vec<String>,
) -> AppResult<RemovedFilesDto> {
    let shared = Arc::clone(&state);
    let slot = Arc::new(parking_lot::Mutex::new(Removal::default()));
    let found = Arc::clone(&slot);
    // The tracks and their files are settled inside the write: under its
    // edit gate, on its connection and before the rows or any file go, so
    // they are those of the tracks this call removes and of no other.
    let generation = permanent_edit(app, state, "remove_from_collection_and_delete_files", Touched::Tracks, move |w| {
        let plan = removal(w.library(), &tracks)?;
        let mut ids = tracks;
        ids.extend(plan.extra.iter().cloned());
        *found.lock() = plan;
        w.delete_tracks(&ids).map(|_| ())
    })
    .await?;
    // Reached only when the removal is committed and the library re-read.
    blocking("delete_removed_files", move || {
        // Held from the read to the last delete: no edit can put a track on
        // one of these files in between.
        let _gate = shared.edit_gate.lock();
        let live = shared.read_db(live_files);
        if let Err(error) = &live {
            tracing::warn!(error = %error, "the collection could not be read after a removal; no file is deleted");
        }
        let plan = std::mem::take(&mut *slot.lock());
        Ok(RemovedFilesDto {
            generation,
            removed: plan.removed,
            extra: plan.extra,
            ..delete_unshared(plan.files, live.as_ref().ok())
        })
    })
    .await
}

/// How many tracks beyond `tracks` Remove from Collection and Delete File
/// would take out of the collection as it is now: the other tracks on the
/// file of one of them. Asked before the confirmation, so that it can name
/// the number. Reads only: the removal settles its own list inside the
/// write, so a count that is stale by then changes nothing but the question.
#[tauri::command]
pub async fn tracks_sharing_files(state: State<'_, Arc<AppState>>, tracks: Vec<String>) -> AppResult<u32> {
    let shared = Arc::clone(&state);
    blocking("tracks_sharing_files", move || {
        let plan = shared.read_db(|db| removal(db, &tracks)).map_err(write_error)?;
        Ok(u32::try_from(plan.extra.len()).unwrap_or(u32::MAX))
    })
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use tauri::Manager;

    #[test]
    fn removal_takes_every_track_on_a_selected_file_and_deletes_the_files_but_never_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let location = rbl_db::fixture::build(dir.path(), rbl_db::fixture::Shape {
            tracks: 9, playlists: 0, history_sessions: 0, ..Default::default()
        }).unwrap();
        let music = dir.path().join("music");
        let folder = music.join("folder");
        std::fs::create_dir_all(&folder).unwrap();
        let named = |name: &str| music.join(name).to_string_lossy().into_owned();
        let (own, twice, other, missing, folder_path) =
            (named("own.mp3"), named("twice.mp3"), named("other.mp3"), named("missing.mp3"), named("folder"));
        for file in [&own, &twice, &other] {
            std::fs::write(file, b"audio").unwrap();
        }
        // The unselected track on `twice` names it in the other spelling
        // Windows opens as the same file, which only the file itself, there
        // on the disk by now, can confirm.
        let respelled = if cfg!(windows) { twice.replace('\\', "/").to_ascii_uppercase() } else { twice.clone() };
        // No file of this machine: two tracks with this text share nothing.
        let streaming = "streaming:track".to_owned();
        let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadWrite).unwrap();
        // Tracks 0 and 5 are on `own`, 1 and 2 on `twice`, 7 and 8 are
        // streaming entries; 2, 6 and 8 are not selected.
        let paths = [&own, &twice, &respelled, &folder_path, &missing, &own, &other, &streaming, &streaming];
        for (index, path) in paths.into_iter().enumerate() {
            db.connection()
                .execute("UPDATE djmdContent SET FolderPath = ?1 WHERE ID = ?2", rusqlite::params![path, rbl_db::fixture::track_id(index)])
                .unwrap();
        }
        let (library, _) = rbl_index::load(&db).unwrap();
        let state = Arc::new(AppState::with_backups(dir.path().join("backups")));
        state.set_library(library, false, db.schema().db_version, 0, location);
        drop(db);
        let app = tauri::test::mock_app();
        app.manage(Arc::clone(&state));
        let selected: Vec<String> = [0, 1, 3, 4, 5, 7].into_iter().map(rbl_db::fixture::track_id).collect();
        let is_live = |index: usize| state.read_db(|db| db.stored_path(&rbl_db::fixture::track_id(index))).unwrap().is_some();

        // The question asked before the confirmation: track 2 would go along.
        let sharing = tauri::async_runtime::block_on(tracks_sharing_files(app.state(), selected.clone())).unwrap();
        assert_eq!(sharing, 1, "one track that is not selected is on a selected track's file");

        // An unfinished library restore refuses every edit, and a removal
        // that is refused takes no track out and deletes no file.
        std::fs::create_dir_all(state.backup_dir()).unwrap();
        let journal = state.backup_dir().join(rbl_backup::journal::NAME);
        std::fs::write(&journal, b"owned unfinished restore").unwrap();
        let refused = tauri::async_runtime::block_on(remove_from_collection_and_delete_files(
            app.handle().clone(), app.state(), selected.clone(),
        ));
        std::fs::remove_file(&journal).unwrap();
        assert!(refused.is_err_and(|error| error.kind == crate::error::ErrorKind::ReadOnly), "the refusal is the command's error");
        assert_eq!((0..9).filter(|&index| is_live(index)).count(), 9, "a refused removal takes no track out");
        assert!(Path::new(&own).is_file() && Path::new(&twice).is_file(), "a refused removal deletes no file");

        let report = tauri::async_runtime::block_on(remove_from_collection_and_delete_files(
            app.handle().clone(), app.state(), selected,
        )).unwrap();

        let still_live: Vec<usize> = (0..9).filter(|&index| is_live(index)).collect();
        assert_eq!(still_live, [6, 8], "the selected tracks and track 2, on a selected track's file, left the collection");
        assert_eq!(report.removed, 7, "six selected tracks and the one taken along");
        assert_eq!(report.extra, [rbl_db::fixture::track_id(2)]);
        assert_eq!(report.generation, state.summary().3);
        assert_eq!(report.deleted, [own.as_str(), twice.as_str()], "several removed tracks on one file are one delete");
        assert!(!Path::new(&own).exists() && !Path::new(&twice).exists(), "the removed tracks' files are gone from the disk");
        assert!(Path::new(&other).is_file(), "the file of a track on another file stays on the disk");
        assert!(folder.is_dir(), "a folder is never removed");
        let failed: Vec<_> = report.failed.iter().map(|f| (f.path.as_str(), f.reason.as_str())).collect();
        assert_eq!(failed, [(folder_path.as_str(), NOT_A_FILE), (missing.as_str(), "The file was already gone.")]);
    }
}
