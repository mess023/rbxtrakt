//! Remove from Collection and Delete File: the tracks leave the library as
//! Remove from Collection takes them out, together with every other track
//! that is on one of their files, then the files are deleted from the disk
//! for good, not moved to the Recycle Bin or the Trash.
//!
//! All Duplicates deletes through the same code, with four differences.
//! Only the tracks it names leave the collection: no track is taken along.
//! The copy that stays takes over their playlists and cues, in the same write.
//! A file that a track still in the collection is on stays on the disk and
//! is reported as kept, not as a file that failed. And whether a track is
//! on a file is settled more strictly: by the file itself where two paths
//! may be two spellings of it, and a file for which that cannot be checked
//! is kept.
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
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

/// Shown for a file All Duplicates kept because the file, or a path that may be the same file, could not be opened to compare them.
const UNSURE: &str = "It could not be checked whether another track in the collection uses this file, so it was kept.";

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

/// One track the delete in All Duplicates takes out of the collection.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateRemovalDto {
    pub track: String,
    /// The copy that stays and takes over the track's playlists and cues;
    /// `None` when no copy of it stays, and nothing is handed over.
    pub keep: Option<String>,
}

/// What the delete in All Duplicates would do to the collection as it is
/// now, for the confirmation.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicatesDeletePreviewDto {
    /// How many of the ids are tracks in the collection.
    pub tracks: u32,
    /// Distinct files that would be deleted.
    pub files: u32,
    /// Their size on the disk, added up.
    pub bytes: u64,
    /// Distinct files that would stay, because a track that is not in the
    /// list is on them or that cannot be checked. They do not count towards
    /// `bytes`.
    pub kept: u32,
}

/// What one delete in All Duplicates removed and what became of the files.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovedDuplicatesDto {
    /// The library generation, as `remove_from_collection` returns it.
    pub generation: u32,
    /// Tracks taken out of the collection: the named ones that were in it.
    pub removed: u32,
    /// Files deleted from the disk.
    pub deleted: Vec<String>,
    /// Files left on the disk because a track still in the collection is
    /// on them.
    pub kept: Vec<String>,
    /// Files that could not be deleted, and files kept because it could not
    /// be checked that no track still in the collection is on them.
    pub failed: Vec<FailedFileDto>,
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
    /// as the first of them spells it. When no track is taken along, only
    /// those that no track which stays is on.
    files: Vec<String>,
    /// When no track is taken along: the files a track which stays is on.
    kept: Vec<String>,
    /// And the files for which that could not be checked.
    unsure: Vec<String>,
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

/// What one call removes: the live tracks among `tracks`, with `take_along`
/// every other live track on the file of one of them, and those files.
/// Without `take_along` the files a track that stays is on are set apart
/// ([`Live::standing`]): here, so that the preview and the write settle it
/// with the same code, and the write while every file is where it was.
///
/// Another track is taken along only through a file of this machine, an
/// absolute path, and only when it is that very file ([`is_known`]). An
/// empty or relative path or a streaming entry is no file, and the tracks
/// that share such a text have nothing in common.
fn removal(db: &rbl_db::Library, tracks: &[String], take_along: bool) -> Result<Removal, rbl_db::DbError> {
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
    if !take_along {
        let mut staying = Live::default();
        for (id, file) in live {
            if !selected.contains(id.as_str()) {
                staying.insert(file);
            }
        }
        let mut seen = Identities::default();
        let mut identity = |path: &str| seen.of(path);
        for file in std::mem::take(&mut plan.files) {
            match staying.standing(&file, &mut identity) {
                Standing::Free => plan.files.push(file),
                Standing::Used => plan.kept.push(file),
                Standing::Unsure => plan.unsure.push(file),
            }
        }
        return Ok(plan);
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

/// The files of the tracks still in the collection.
#[derive(Default)]
struct Live {
    /// Each file as [`same_file_key`] folds it.
    keys: HashSet<String>,
    /// The files of this machine by [`name_key`], as their tracks spell them.
    by_name: HashMap<String, Vec<String>>,
    /// Those among them whose file name may be the short name Windows keeps
    /// for a file of any other name ([`may_be_short`]).
    short: Vec<String>,
}

/// Whether a track still in the collection is on a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// None is: the file may be deleted.
    Free,
    /// One is: the file stays.
    Used,
    /// That could not be checked: the file stays too.
    Unsure,
}

impl Live {
    /// Takes in the file of one more track.
    fn insert(&mut self, file: String) {
        self.keys.insert(same_file_key(&file));
        if Path::new(&file).is_absolute() {
            let name = name_key(&file);
            if may_be_short(&name) {
                self.short.push(file.clone());
            }
            self.by_name.entry(name).or_default().push(file);
        }
    }

    /// Whether a track still in the collection has `file`'s folded key.
    fn has_key(&self, file: &str) -> bool {
        self.keys.contains(&same_file_key(file))
    }

    /// Whether a track still in the collection is on `file`: it has the
    /// folded key, or one of its paths that may be another spelling of
    /// `file` opens as that very file, as a mapped drive beside its network
    /// path, a path through a junction or a short name does. Those paths
    /// are the ones with `file`'s file name and the ones with a short name
    /// ([`may_be_short`]), and every path when `file` has one itself.
    /// `identity` opens a path ([`Identities::of`]).
    ///
    /// All Duplicates asks this: there the file of the copy that stays must
    /// stay. So when `file`, or a path that may be it, cannot be opened for
    /// another reason than that nothing is there, the answer is
    /// [`Standing::Unsure`] and the file is kept.
    // ponytail: still not recognised is a file a track is on under another
    // file name that is no short name: a hard link or a link to the file under
    // another name, a trailing dot or space, a name NTFS folds and
    // `to_lowercase` does not. Nor is a path at which nothing is found now,
    // as on a mapped drive that is not connected. A file with a short name
    // of its own opens every file of the collection, once per call. Keep the
    // identity of every live file if any of these ever has to hold.
    fn standing<I: PartialEq>(&self, file: &str, identity: &mut impl FnMut(&str) -> Result<I, std::io::ErrorKind>) -> Standing {
        if self.has_key(file) {
            return Standing::Used;
        }
        let name = name_key(file);
        let others: Vec<&str> = if may_be_short(&name) {
            self.by_name.values().flatten().map(String::as_str).collect()
        } else {
            self.by_name.get(&name).into_iter().flatten().chain(&self.short).map(String::as_str).collect()
        };
        // Only a file that may be one of these is worth opening.
        if others.is_empty() {
            return Standing::Free;
        }
        let own = match identity(file) {
            Ok(own) => own,
            // Nothing is there to delete, so nothing has to be kept.
            Err(std::io::ErrorKind::NotFound) => return Standing::Free,
            Err(_) => return Standing::Unsure,
        };
        let mut unsure = false;
        for other in others {
            match identity(other) {
                Ok(found) if found == own => return Standing::Used,
                // Another file, or a path at which nothing is now.
                Ok(_) | Err(std::io::ErrorKind::NotFound) => {}
                Err(_) => unsure = true,
            }
        }
        if unsure {
            Standing::Unsure
        } else {
            Standing::Free
        }
    }
}

/// The file identity of each path asked about within one call, so that no
/// path is opened twice. An error is kept as its kind.
#[derive(Default)]
struct Identities(HashMap<String, Result<rbl_core::durable::FileIdentity, std::io::ErrorKind>>);

impl Identities {
    fn of(&mut self, path: &str) -> Result<rbl_core::durable::FileIdentity, std::io::ErrorKind> {
        *self
            .0
            .entry(path.to_owned())
            .or_insert_with(|| rbl_core::durable::file_identity_at(Path::new(path)).map_err(|error| error.kind()))
    }
}

/// The file name of a path in lower case: what two paths to one file have
/// in common when their folders are spelled differently.
fn name_key(path: &str) -> String {
    Path::new(path).file_name().map_or_else(String::new, |name| name.to_string_lossy().to_lowercase())
}

/// Whether a file name may be a short name: those have a `~` with a digit
/// after it, as `SONG~1.MP3`, or a letter where a file server made them.
fn may_be_short(name: &str) -> bool {
    name.split('~').skip(1).any(|rest| rest.starts_with(|c: char| c.is_ascii_alphanumeric()))
}

/// The file of every track still in the collection.
fn live_files(db: &rbl_db::Library) -> Result<Live, rbl_db::DbError> {
    let resolver = db.track_paths();
    let mut live = Live::default();
    for (_, stored) in &db.stored_paths()? {
        live.insert(resolver.resolve(stored));
    }
    Ok(live)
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

/// The metadata of `file` when it is one [`delete_regular_file`] deletes: a
/// regular file. A directory is none, and neither is a link, whose target
/// is not the track's own file. The error is the sentence the user reads.
fn regular_file(file: &Path) -> Result<std::fs::Metadata, String> {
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
    Ok(found)
}

/// Deletes `file` when it is a regular file ([`regular_file`]). The error
/// is the sentence the user reads.
fn delete_regular_file(file: &Path) -> Result<(), String> {
    regular_file(file)?;
    std::fs::remove_file(file).map_err(|e| why_kept(&e))
}

/// What became of the files of one call.
#[derive(Default)]
struct Sorted {
    deleted: Vec<String>,
    /// Left on the disk because a track still in the collection is on
    /// them; empty unless the caller lists these apart.
    kept: Vec<String>,
    failed: Vec<FailedFileDto>,
}

/// Deletes each of `files`, the distinct files [`removal`] listed, and
/// sorts them into the report's lists. `live` is [`live_files`] read after
/// the removal: a file whose folded key is found there is not deleted, and
/// `None`, when it could not be read, deletes nothing. Such a file is one
/// that failed. With `list_kept` it is one that was kept, and so is a file
/// a track still in the collection is on under another spelling, while a
/// file for which that cannot be checked is one that failed
/// ([`Live::standing`]). Only ever calls `std::fs::remove_file`, so no
/// directory goes.
fn delete_unshared(files: Vec<String>, live: Option<&Live>, list_kept: bool) -> Sorted {
    let mut report = Sorted::default();
    let mut seen = Identities::default();
    let mut identity = |path: &str| seen.of(path);
    for file in files {
        // Nothing but a file of this machine is ever touched.
        if !Path::new(&file).is_absolute() {
            continue;
        }
        let standing = live.map(|live| {
            if list_kept {
                live.standing(&file, &mut identity)
            } else if live.has_key(&file) {
                Standing::Used
            } else {
                Standing::Free
            }
        });
        let outcome = match standing {
            None => Err(UNCHECKED.to_owned()),
            Some(Standing::Used) if list_kept => {
                report.kept.push(file);
                continue;
            }
            Some(Standing::Used) => Err(STILL_USED.to_owned()),
            Some(Standing::Unsure) => Err(UNSURE.to_owned()),
            Some(Standing::Free) => delete_regular_file(Path::new(&file)),
        };
        match outcome {
            Ok(()) => report.deleted.push(file),
            Err(reason) => report.failed.push(FailedFileDto { path: file, reason }),
        }
    }
    report
}

/// The removal and the deletes both commands are: the tracks leave the
/// collection in one write, with `take_along` together with every other
/// track on the file of one of them, and only then is each of their files
/// deleted. Without `take_along` a file that a track still in the
/// collection is on is listed as kept rather than as one that failed: the
/// write sets those apart ([`removal`]), and the files it leaves are
/// checked once more after it. `handovers` are the tracks whose playlists
/// and cues go to a copy that stays, each with that copy, in the same write
/// ([`rbl_db::write::Writer::delete_tracks_handing_over`]).
/// Answers the generation, what the write took out and what became of the
/// files. If the removal fails, no file is touched.
async fn remove_and_delete<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, Arc<AppState>>,
    name: &'static str,
    tracks: Vec<String>,
    handovers: Vec<(String, String)>,
    take_along: bool,
) -> AppResult<(u32, Removal, Sorted)> {
    let shared = Arc::clone(&state);
    let slot = Arc::new(parking_lot::Mutex::new(Removal::default()));
    let found = Arc::clone(&slot);
    // The tracks and their files are settled inside the write: under its
    // edit gate, on its connection and before the rows or any file go, so
    // they are those of the tracks this call removes and of no other.
    let generation = permanent_edit(app, state, name, Touched::Tracks, move |w| {
        let plan = removal(w.library(), &tracks, take_along)?;
        let mut ids = tracks;
        ids.extend(plan.extra.iter().cloned());
        *found.lock() = plan;
        w.delete_tracks_handing_over(&ids, &handovers).map(|_| ())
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
        let mut plan = std::mem::take(&mut *slot.lock());
        let files = delete_unshared(std::mem::take(&mut plan.files), live.as_ref().ok(), !take_along);
        Ok((generation, plan, files))
    })
    .await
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
    let (generation, plan, files) =
        remove_and_delete(app, state, "remove_from_collection_and_delete_files", tracks, Vec::new(), true).await?;
    Ok(RemovedFilesDto { generation, removed: plan.removed, extra: plan.extra, deleted: files.deleted, failed: files.failed })
}

/// The delete in All Duplicates: the tracks named leave the library and
/// every playlist as `remove_from_collection` takes them out, and no other
/// track with them. The copy each of them names to stay first takes over its
/// playlists and cues, in the same write: a copy that is no longer in the
/// collection, or that is itself among the tracks to delete, refuses the
/// call. Only then is each of their files deleted for good,
/// except a file that a track still in the collection is on: that one
/// stays on the disk and is listed as kept, so the copy that was left
/// unticked keeps its file. That is settled inside the write and checked
/// once more after it, and a file for which it cannot be checked stays too
/// and is reported with the reason. Everything else is as in
/// [`remove_from_collection_and_delete_files`]: only a regular file is
/// deleted, never a folder, a file that could not be deleted is reported
/// with the reason rather than an error, and if the removal fails, no file
/// is touched.
#[tauri::command]
pub async fn remove_duplicates_and_delete_files<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, Arc<AppState>>,
    tracks: Vec<DuplicateRemovalDto>,
) -> AppResult<RemovedDuplicatesDto> {
    let mut named = Vec::with_capacity(tracks.len());
    let mut handovers = Vec::new();
    for DuplicateRemovalDto { track, keep } in tracks {
        if let Some(keep) = keep {
            handovers.push((track.clone(), keep));
        }
        named.push(track);
    }
    let (generation, plan, files) =
        remove_and_delete(app, state, "remove_duplicates_and_delete_files", named, handovers, false).await?;
    let mut kept = plan.kept;
    kept.extend(files.kept);
    let mut failed: Vec<FailedFileDto> =
        plan.unsure.into_iter().map(|path| FailedFileDto { path, reason: UNSURE.to_owned() }).collect();
    failed.extend(files.failed);
    Ok(RemovedDuplicatesDto { generation, removed: plan.removed, deleted: files.deleted, kept, failed })
}

/// What [`remove_duplicates_and_delete_files`] would do with `tracks` in
/// the collection as it is now, asked before the confirmation so that it
/// can name the number of tracks and the size. A file counts as kept by
/// the very test the delete applies inside its write ([`removal`]), and as
/// deleted when it is a regular file on the disk now; a file that is not
/// there counts for nothing. One that would stay because it cannot be
/// checked counts as kept too. Reads only: the delete settles its own list inside the write,
/// so a preview that is stale by then changes nothing but the question.
#[tauri::command]
pub async fn duplicates_delete_preview(state: State<'_, Arc<AppState>>, tracks: Vec<String>) -> AppResult<DuplicatesDeletePreviewDto> {
    let shared = Arc::clone(&state);
    blocking("duplicates_delete_preview", move || {
        let plan = shared.read_db(|db| removal(db, &tracks, false)).map_err(write_error)?;
        let (mut files, mut bytes) = (0_u32, 0_u64);
        for file in &plan.files {
            if let Ok(found) = regular_file(Path::new(file)) {
                files += 1;
                bytes += found.len();
            }
        }
        let kept = u32::try_from(plan.kept.len() + plan.unsure.len()).unwrap_or(u32::MAX);
        Ok(DuplicatesDeletePreviewDto { tracks: plan.removed, files, bytes, kept })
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
        let plan = shared.read_db(|db| removal(db, &tracks, true)).map_err(write_error)?;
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

/// The delete in All Duplicates, in a module of its own so that the test
/// above stays as it was.
#[cfg(test)]
#[allow(clippy::pedantic, clippy::unwrap_used)]
mod all_duplicates_tests {
    use super::*;
    use tauri::Manager;

    /// `tracks` as the screen sends them when no copy stays.
    fn without_heir(tracks: &[String]) -> Vec<DuplicateRemovalDto> {
        tracks.iter().map(|track| DuplicateRemovalDto { track: track.clone(), keep: None }).collect()
    }

    #[test]
    fn only_the_named_duplicates_leave_and_a_file_another_track_is_on_stays() {
        let dir = tempfile::tempdir().unwrap();
        let location = rbl_db::fixture::build(dir.path(), rbl_db::fixture::Shape {
            tracks: 8, playlists: 0, history_sessions: 0, ..Default::default()
        }).unwrap();
        let music = dir.path().join("music");
        let folder = music.join("folder");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(music.join("linked")).unwrap();
        let named = |name: &str| music.join(name).to_string_lossy().into_owned();
        let (own, shared, other, missing, folder_path) =
            (named("own.mp3"), named("shared.mp3"), named("other.mp3"), named("missing.mp3"), named("folder"));
        let (best, linked) = (named("best.mp3"), music.join("linked").join("best.mp3").to_string_lossy().into_owned());
        std::fs::write(&own, b"12345").unwrap();
        std::fs::write(&shared, b"1234567").unwrap();
        std::fs::write(&other, b"123").unwrap();
        std::fs::write(&best, b"123456789").unwrap();
        // One file under a second path that no folding makes equal to the
        // first, as a mapped drive beside its network path is.
        std::fs::hard_link(&best, &linked).unwrap();
        // The track that stays on `shared` names it in the other spelling
        // Windows opens as the same file.
        let respelled = if cfg!(windows) { shared.replace('\\', "/").to_ascii_uppercase() } else { shared.clone() };
        let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadWrite).unwrap();
        // Tracks 1 and 2 are on `shared`, 6 and 7 on `best`; 2, 4 and 7 are
        // not ticked.
        let paths = [&own, &shared, &respelled, &folder_path, &other, &missing, &linked, &best];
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
        let mut ticked: Vec<String> = [0, 1, 3, 5, 6].into_iter().map(rbl_db::fixture::track_id).collect();
        // An id that names no track counts for nothing and removes nothing.
        ticked.push("999999".to_owned());
        let is_live = |index: usize| state.read_db(|db| db.stored_path(&rbl_db::fixture::track_id(index))).unwrap().is_some();

        // The question asked before the confirmation: five tracks, and of
        // their files only `own` would go. `shared` stays for track 2 and
        // `best` for track 7, and neither counts towards the size; a folder
        // and a file that is not there count for nothing.
        let preview = tauri::async_runtime::block_on(duplicates_delete_preview(app.state(), ticked.clone())).unwrap();
        assert_eq!((preview.tracks, preview.files, preview.bytes, preview.kept), (5, 1, 5, 2));
        assert!(Path::new(&own).is_file(), "the preview deletes nothing");

        // A removal that is refused takes no track out and deletes no file.
        std::fs::create_dir_all(state.backup_dir()).unwrap();
        let journal = state.backup_dir().join(rbl_backup::journal::NAME);
        std::fs::write(&journal, b"owned unfinished restore").unwrap();
        let refused = tauri::async_runtime::block_on(remove_duplicates_and_delete_files(
            app.handle().clone(), app.state(), without_heir(&ticked),
        ));
        std::fs::remove_file(&journal).unwrap();
        assert!(refused.is_err_and(|error| error.kind == crate::error::ErrorKind::ReadOnly), "the refusal is the command's error");
        assert_eq!((0..8).filter(|&index| is_live(index)).count(), 8, "a refused removal takes no track out");
        assert!(Path::new(&own).is_file() && Path::new(&shared).is_file(), "a refused removal deletes no file");

        let report = tauri::async_runtime::block_on(remove_duplicates_and_delete_files(
            app.handle().clone(), app.state(), without_heir(&ticked),
        )).unwrap();

        let still_live: Vec<usize> = (0..8).filter(|&index| is_live(index)).collect();
        assert_eq!(still_live, [2, 4, 7], "only the ticked tracks left: tracks 2 and 7, on a ticked track's file, are still in the collection");
        assert_eq!(report.removed, 5, "the id that names no track is not counted");
        assert_eq!(report.generation, state.summary().3);
        assert_eq!(report.deleted, [own.as_str()]);
        assert_eq!(report.kept, [shared.as_str(), linked.as_str()], "a file a track still in the collection is on is kept, not failed");
        assert!(!Path::new(&own).exists(), "the ticked track's own file is gone from the disk");
        assert!(Path::new(&shared).is_file() && Path::new(&other).is_file(), "the files of the tracks that stay are on the disk");
        assert!(Path::new(&best).is_file() && Path::new(&linked).is_file(), "the file a track that stays is on under another path is on the disk");
        assert!(folder.is_dir(), "a folder is never removed");
        let failed: Vec<_> = report.failed.iter().map(|f| (f.path.as_str(), f.reason.as_str())).collect();
        assert_eq!(failed, [(folder_path.as_str(), NOT_A_FILE), (missing.as_str(), "The file was already gone.")]);
    }

    /// A path of this machine on any platform; no file is at it.
    fn at(name: &str) -> String {
        format!("{}/{name}", if cfg!(windows) { "C:\\music" } else { "/music" })
    }

    /// [`Live::standing`] of `file` when each path opens as `opens` says,
    /// and nothing is at a path that is not listed.
    fn standing_of(live: &Live, file: &str, opens: &[(&str, Result<u8, std::io::ErrorKind>)]) -> Standing {
        live.standing(file, &mut |path: &str| {
            opens.iter().find(|(known, _)| *known == path).map_or(Err(std::io::ErrorKind::NotFound), |&(_, identity)| identity)
        })
    }

    #[test]
    fn a_file_stays_when_a_live_track_is_on_it_or_when_that_cannot_be_checked() {
        const DENIED: std::io::ErrorKind = std::io::ErrorKind::PermissionDenied;
        let (ticked, namesake, short_name, unrelated, lone, short_ticked) =
            (at("x/song.mp3"), at("a/song.mp3"), at("b/SONG~1.MP3"), at("c/other.mp3"), at("x/lone.mp3"), at("x/OTHER~1.MP3"));
        let mut live = Live::default();
        for file in [&namesake, &short_name, &unrelated] {
            live.insert(file.clone());
        }
        let (file, same_name, short, other) = (ticked.as_str(), namesake.as_str(), short_name.as_str(), unrelated.as_str());

        // A track that stays has the path itself: no file is opened.
        assert_eq!(standing_of(&live, same_name, &[]), Standing::Used);
        // The same file under its name in another folder, as a mapped
        // drive beside its network path is.
        assert_eq!(standing_of(&live, file, &[(file, Ok(1)), (same_name, Ok(1))]), Standing::Used);
        // Another file of that name, and nothing at the short name.
        assert_eq!(standing_of(&live, file, &[(file, Ok(1)), (same_name, Ok(2))]), Standing::Free);
        // The same file under a short name.
        assert_eq!(standing_of(&live, file, &[(file, Ok(1)), (short, Ok(1))]), Standing::Used);
        // A path that may be the file cannot be opened: not known, so kept.
        assert_eq!(standing_of(&live, file, &[(file, Ok(1)), (same_name, Err(DENIED))]), Standing::Unsure);
        // Neither can the file itself.
        assert_eq!(standing_of(&live, file, &[(file, Err(DENIED)), (same_name, Ok(1))]), Standing::Unsure);
        // A path that is the file decides, whatever the others did.
        assert_eq!(standing_of(&live, file, &[(file, Ok(1)), (same_name, Err(DENIED)), (short, Ok(1))]), Standing::Used);
        // Nothing is at the file's own path: nothing to delete or to keep.
        assert_eq!(standing_of(&live, file, &[(same_name, Ok(1))]), Standing::Free);
        // No path of a track that stays may be this file, so none is
        // opened. A path with a short name may be any file.
        let mut plain = Live::default();
        plain.insert(unrelated.clone());
        assert_eq!(standing_of(&plain, &lone, &[(lone.as_str(), Err(DENIED))]), Standing::Free);
        assert_eq!(standing_of(&live, &lone, &[(lone.as_str(), Err(DENIED))]), Standing::Unsure);
        // A file with a short name of its own may be any file: every path is asked.
        assert_eq!(standing_of(&live, &short_ticked, &[(short_ticked.as_str(), Ok(3)), (other, Ok(3))]), Standing::Used);
        // The ceiling: another file name that is no short name is not asked about.
        assert_eq!(standing_of(&live, file, &[(file, Ok(3)), (other, Ok(3))]), Standing::Free);
        // A `~` with a space after it is a plain name, so it is not opened.
        let mut tilde = Live::default();
        tilde.insert(at("c/one ~ two.mp3"));
        assert_eq!(standing_of(&tilde, &lone, &[(lone.as_str(), Err(DENIED))]), Standing::Free);
    }

    #[test]
    fn nothing_is_deleted_when_the_collection_cannot_be_read_and_only_a_file_of_this_machine_is_touched() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("kept.mp3").to_string_lossy().into_owned();
        std::fs::write(&file, b"audio").unwrap();
        // `None`: the collection could not be read after the removal.
        let report = delete_unshared(vec![file.clone()], None, true);
        assert!(Path::new(&file).is_file(), "nothing says the file is free to delete");
        assert!(report.deleted.is_empty() && report.kept.is_empty());
        let failed: Vec<_> = report.failed.iter().map(|f| (f.path.as_str(), f.reason.as_str())).collect();
        assert_eq!(failed, [(file.as_str(), UNCHECKED)]);

        // A relative, an empty and a streaming path are no file of this
        // machine: passed over, and reported in no list.
        let no_files = vec!["relative.mp3".to_owned(), String::new(), "streaming:track".to_owned()];
        let report = delete_unshared(no_files, Some(&Live::default()), true);
        assert!(report.deleted.is_empty() && report.kept.is_empty() && report.failed.is_empty());
    }

    #[test]
    fn a_file_several_ticked_tracks_are_on_goes_once_and_only_when_the_last_of_them_leaves() {
        let dir = tempfile::tempdir().unwrap();
        let location = rbl_db::fixture::build(dir.path(), rbl_db::fixture::Shape {
            tracks: 7, playlists: 0, history_sessions: 0, ..Default::default()
        }).unwrap();
        let music = dir.path().join("music");
        std::fs::create_dir_all(&music).unwrap();
        let named = |name: &str| music.join(name).to_string_lossy().into_owned();
        let (pair, split) = (named("pair.mp3"), named("split.mp3"));
        std::fs::write(&pair, b"1234").unwrap();
        std::fs::write(&split, b"123456").unwrap();
        // The second track on `pair` names it in the other spelling Windows
        // opens as the same file.
        let respelled = if cfg!(windows) { pair.replace('\\', "/").to_ascii_uppercase() } else { pair.clone() };
        // No files of this machine.
        let (relative, empty, streaming) = ("relative.mp3".to_owned(), String::new(), "streaming:track".to_owned());
        let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadWrite).unwrap();
        // Tracks 0 and 1 are on `pair`, 2 and 3 on `split`.
        let paths = [&pair, &respelled, &split, &split, &relative, &empty, &streaming];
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
        // Every track but 3, the second one on `split`.
        let first: Vec<String> = [0, 1, 2, 4, 5, 6].into_iter().map(rbl_db::fixture::track_id).collect();
        let second = vec![rbl_db::fixture::track_id(3)];

        let preview = tauri::async_runtime::block_on(duplicates_delete_preview(app.state(), first.clone())).unwrap();
        assert_eq!((preview.tracks, preview.files, preview.bytes, preview.kept), (6, 1, 4, 1));

        // Both tracks on `pair` leave in one call: one delete, reported
        // once. Of `split` one track stays, and so does the file. The paths
        // that are no file of this machine are in no list.
        let report = tauri::async_runtime::block_on(remove_duplicates_and_delete_files(
            app.handle().clone(), app.state(), without_heir(&first),
        )).unwrap();
        assert_eq!(report.removed, 6);
        assert_eq!(report.deleted, [pair.as_str()]);
        assert_eq!(report.kept, [split.as_str()]);
        assert!(report.failed.is_empty());
        assert!(!Path::new(&pair).exists() && Path::new(&split).is_file());

        // The last track on `split` leaves in a second call: now it goes.
        let report = tauri::async_runtime::block_on(remove_duplicates_and_delete_files(
            app.handle().clone(), app.state(), without_heir(&second),
        )).unwrap();
        assert_eq!(report.removed, 1);
        assert_eq!(report.deleted, [split.as_str()]);
        assert!(report.kept.is_empty() && report.failed.is_empty());
        assert!(!Path::new(&split).exists());
    }

    #[test]
    fn playlists_and_cues_go_to_the_copy_that_stays_or_nothing_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        // Playlist 0 holds tracks 0, 1 and 2; track 3 is in none.
        let location = rbl_db::fixture::build(dir.path(), rbl_db::fixture::Shape {
            tracks: 4, playlists: 1, tracks_per_playlist: 3, history_sessions: 0, ..Default::default()
        }).unwrap();
        let file = dir.path().join("copy.mp3").to_string_lossy().into_owned();
        std::fs::write(&file, b"audio").unwrap();
        let id = rbl_db::fixture::track_id;
        let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadWrite).unwrap();
        db.connection().execute("UPDATE djmdContent SET FolderPath = ?1 WHERE ID = ?2", rusqlite::params![file, id(1)]).unwrap();
        drop(db);
        let mut writer = rbl_db::write::Writer::open(location.clone(), dir.path().join("fixture-backups")).unwrap();
        writer.add_cue(&id(1), 2, 30_000).unwrap();
        writer.add_cue(&id(1), 0, 1_000).unwrap();
        drop(writer);
        let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
        let (library, _) = rbl_index::load(&db).unwrap();
        let state = Arc::new(AppState::with_backups(dir.path().join("backups")));
        state.set_library(library, false, db.schema().db_version, 0, location);
        drop(db);
        let app = tauri::test::mock_app();
        app.manage(Arc::clone(&state));
        let remove = |json: &str| {
            // As the interface sends it.
            let tracks: Vec<DuplicateRemovalDto> = serde_json::from_str(json).unwrap();
            tauri::async_runtime::block_on(remove_duplicates_and_delete_files(app.handle().clone(), app.state(), tracks))
        };
        // What the index, which every view reads, says.
        let playlist = || -> Vec<String> {
            let library = state.library().unwrap();
            let playlists = library.playlists();
            playlists.members[0].iter().map(|&row| library.ids[row as usize].to_string()).collect()
        };
        let cues = |track: &str| -> Vec<(u8, u32)> {
            let library = state.library().unwrap();
            let Some(row) = library.row_of(track) else { return Vec::new() };
            library.cues_of(row).iter().map(|cue| (cue.kind, cue.position_ms)).collect()
        };
        assert_eq!(playlist(), [id(0), id(1), id(2)]);

        // The copy that should stay is gone, or is ticked itself: refused.
        let (one, three) = (id(1), id(3));
        for json in [
            format!(r#"[{{"track":"{one}","keep":"999999"}}]"#),
            format!(r#"[{{"track":"{one}","keep":"{three}"}},{{"track":"{three}","keep":null}}]"#),
        ] {
            let refused = remove(&json);
            assert!(refused.is_err_and(|error| error.kind == crate::error::ErrorKind::Conflict), "{json}");
            assert!(Path::new(&file).is_file(), "a refused call deletes no file");
            let live = state.read_db(|db| db.stored_path(&id(1))).unwrap();
            assert!(live.is_some(), "a refused call takes no track out");
            assert_eq!(playlist(), [id(0), id(1), id(2)]);
        }

        let report = remove(&format!(r#"[{{"track":"{one}","keep":"{three}"}}]"#)).unwrap();
        assert_eq!((report.removed, report.deleted), (1, vec![file.clone()]));
        assert_eq!(playlist(), [id(0), id(3), id(2)], "the copy that stays took the deleted copy's place");
        assert_eq!(cues(&three), [(0, 1_000), (2, 30_000)]);
        assert!(!Path::new(&file).exists());

        // No copy stays: the track leaves the playlist and nothing takes its place.
        remove(&format!(r#"[{{"track":"{three}","keep":null}}]"#)).unwrap();
        assert_eq!(playlist(), [id(0), id(2)]);
    }
}
