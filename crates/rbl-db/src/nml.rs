//! A Traktor collection (`collection.nml`): importing it into the library.
//!
//! The rule is "only fill in what is missing". A track whose file is already
//! in the library keeps every value it has and gains only the tags, cues and
//! loops it lacks; a track that is new goes in through
//! [`Writer::import_file`] and then takes every value the collection holds.
//! A playlist that already stands in the library only gets the tracks it is
//! missing appended. Everything goes through the writer's own paths, as
//! [`crate::xml::import`] does, so every row lands in the shape the writer
//! already makes.
//!
//! Positions in a collection are on Traktor's timeline; the caller's
//! `offset_ms` (`rbl_core::mpeg::traktor_offset_ms_at` in the app) is
//! subtracted from each. Beat grids, `MIX`, cue colours and smart lists are
//! not imported, and neither is any cue named `AutoGrid`, which Traktor
//! makes itself when it analyses a track. A hot cue keeps its slot (A to C
//! are `Kind` 1 to 3, D to H 5 to 9) unless the slot holds another cue, when
//! it becomes a memory cue. A write the writer refuses (a tag, a cue, a
//! folder, a playlist or its tracks) is reported and the import goes on,
//! unless the refusal is that rekordbox is running.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rbl_core::musickey::{self, Key};
use rbl_core::nml::location::path_of;
use rbl_core::nml::{cue_name, key_name, normalized_key, rekordbox_colour, CueKind, NmlCue, NmlDocument, NmlNode, NmlTrack, PathStyle};
use rusqlite::params;

use crate::details::{track_details, TrackDetails};
use crate::write::{TrackField, Writer, ATTRIBUTE_FOLDER, ATTRIBUTE_PLAYLIST, ROOT};
use crate::xml::existing_node;
use crate::{DbError, Library, Result};

/// A Traktor cue within this many milliseconds of one the track already has
/// (and of the same kind, cue or loop) is that cue.
pub const CUE_MATCH_MS: u32 = 5;

/// Traktor's own playlists at the top of the tree, never imported.
const SYSTEM_PLAYLISTS: [&str; 2] = ["_LOOPS", "_RECORDINGS"];

/// The name of the cue Traktor makes itself when it analyses a track.
const AUTO_GRID: &str = "AutoGrid";

/// The lowest and highest tempo taken from a collection; anything else is noise.
const BPM_RANGE: std::ops::RangeInclusive<f64> = 20.0..=400.0;

/// How to read the collection's paths and timeline.
pub struct NmlImportOptions<'a> {
    /// How a `LOCATION` names a file on this system.
    pub style: PathStyle<'a>,
    /// Milliseconds Traktor's timeline runs ahead of rekordbox's for a file;
    /// subtracted from every position.
    pub offset_ms: &'a dyn Fn(&Path) -> f64,
}

/// What importing a collection did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NmlImportReport {
    /// Tracks added to the library.
    pub imported: usize,
    /// Tracks whose file was already in the library.
    pub existing: usize,
    /// One line per track left out, or per value not written, saying why.
    pub skipped: Vec<String>,
    /// Tags written: every differing one on a new track, empty ones on an existing track.
    pub fields_filled: usize,
    pub cues_added: usize,
    pub loops_added: usize,
    /// Cues and loops the track already had, within [`CUE_MATCH_MS`].
    pub cues_already_there: usize,
    /// Hot cues whose slot held another cue, added as memory cues instead.
    pub hot_cues_as_memory: usize,
    pub folders_created: usize,
    pub playlists_created: usize,
    /// Tracks added to playlists, new and existing.
    pub playlist_tracks_added: usize,
    /// Names of the smart lists left out.
    pub smart_lists_skipped: Vec<String>,
    /// Tracks with a Traktor beat grid, which is not imported.
    pub grids_not_imported: usize,
    /// Cues named `AutoGrid`, which Traktor makes itself, left out.
    pub auto_grid_cues_skipped: usize,
    /// The tracks that are new, `(id, title)`, so they can be analysed.
    pub tracks: Vec<(String, String)>,
}

/// Imports a parsed collection through the writer.
///
/// `progress` is told how many tracks are done of how many, after each.
pub fn import(
    writer: &mut Writer,
    document: &NmlDocument,
    options: &NmlImportOptions<'_>,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<NmlImportReport> {
    let mut report = NmlImportReport::default();
    // Normalized `PRIMARYKEY` → the library's content id, for the playlists.
    let mut ids: HashMap<String, String> = HashMap::with_capacity(document.tracks.len());
    let total = document.tracks.len();
    for (done, track) in document.tracks.iter().enumerate() {
        let label = label_of(track);
        if let Some((id, path, new)) = resolve(writer, track, options.style, &label, &mut report)? {
            let mut target = Target { writer: &mut *writer, id: &id, label: &label, new, report: &mut report };
            target.fill_fields(track)?;
            if !track.cues.is_empty() {
                let offset = (options.offset_ms)(path.as_path());
                target.add_cues(track, offset)?;
            }
            if !track.grid.is_empty() {
                report.grids_not_imported += 1;
            }
            if new {
                report.tracks.push((id.clone(), track.title.clone()));
            }
            ids.insert(normalized_key(&track.location.primary_key()), id);
        }
        progress(done + 1, total);
    }
    let mut tree = Tree { writer, ids: &ids, claimed: HashSet::new(), report: &mut report };
    tree.nodes(&document.playlists, ROOT, true)?;
    Ok(report)
}

/// `Artist — Title`, or the title alone, for the report.
fn label_of(track: &NmlTrack) -> String {
    let title = if track.title.is_empty() { track.location.file.as_str() } else { track.title.as_str() };
    if track.artist.is_empty() {
        title.to_owned()
    } else {
        format!("{} — {title}", track.artist)
    }
}

/// The library's id for a track's file, the file, and whether it was imported
/// now; `None`, with the reason in `skipped`, when there is no file to use.
fn resolve(
    writer: &mut Writer,
    track: &NmlTrack,
    style: PathStyle<'_>,
    label: &str,
    report: &mut NmlImportReport,
) -> Result<Option<(String, PathBuf, bool)>> {
    let Some(path) = path_of(&track.location, style) else {
        report.skipped.push(format!("{label}: not a local file"));
        return Ok(None);
    };
    if !path.is_file() {
        report.skipped.push(format!("{label}: {} is not there", path.display()));
        return Ok(None);
    }
    let mut found = match writer.track_id_at(&path) {
        Ok(found) => found,
        Err(DbError::WriteRefused(reason) | DbError::Conflict(reason)) => {
            report.skipped.push(format!("{label}: {reason}"));
            return Ok(None);
        }
        Err(other) => return Err(other),
    };
    // Windows names are not case sensitive, but `track_id_at` matches the
    // stored path exactly beyond the drive letter.
    if found.is_none() && cfg!(windows) {
        let mut ids = ids_ignoring_case(writer.library().connection(), &path)?;
        if ids.len() > 1 {
            report.skipped.push(format!("{label}: {} tracks in the library differ from its path only in case", ids.len()));
            return Ok(None);
        }
        found = ids.pop();
    }
    if let Some(id) = found {
        report.existing += 1;
        return Ok(Some((id, path, false)));
    }
    match writer.import_file(&path) {
        Ok(id) => {
            report.imported += 1;
            Ok(Some((id, path, true)))
        }
        Err(error @ DbError::WriteRefused(_)) if rekordbox_blocks(writer.library()) => Err(error),
        Err(DbError::WriteRefused(reason)) => {
            if let Some(id) = writer.track_id_at(&path)? {
                report.existing += 1;
                Ok(Some((id, path, false)))
            } else {
                report.skipped.push(format!("{label}: {reason}"));
                Ok(None)
            }
        }
        Err(other) => Err(other),
    }
}

/// The live tracks whose `FolderPath` is this file's path but for ASCII
/// case, in either separator spelling.
fn ids_ignoring_case(connection: &rusqlite::Connection, path: &Path) -> Result<Vec<String>> {
    let native = path.to_string_lossy().into_owned();
    let unified = native.replace('\\', "/");
    let mut stmt = connection.prepare(
        "SELECT ID FROM djmdContent WHERE rb_local_deleted = 0
         AND (FolderPath = ?1 COLLATE NOCASE OR FolderPath = ?2 COLLATE NOCASE) ORDER BY ID LIMIT 2",
    )?;
    let rows = stmt.query_map(params![unified, native], |r| r.get::<_, String>(0))?;
    let mut ids = Vec::new();
    for id in rows {
        ids.push(id?);
    }
    Ok(ids)
}

/// Whether the writer refuses because rekordbox is running: the same test
/// `Writer` makes before every write. Every later write would be refused
/// too, so the import stops rather than reporting each one.
fn rekordbox_blocks(library: &Library) -> bool {
    library.location().is_real_install && crate::is_rekordbox_running()
}

/// One write. A refusal or conflict is reported as `"{what}: {reason}"` and
/// the import goes on; rekordbox running, or any other error, stops it.
fn attempt<T>(
    writer: &mut Writer,
    report: &mut NmlImportReport,
    what: &str,
    action: impl FnOnce(&mut Writer) -> Result<T>,
) -> Result<Option<T>> {
    match action(&mut *writer) {
        Ok(value) => Ok(Some(value)),
        Err(error @ DbError::WriteRefused(_)) if rekordbox_blocks(writer.library()) => Err(error),
        Err(DbError::WriteRefused(reason) | DbError::Conflict(reason)) => {
            report.skipped.push(format!("{what}: {reason}"));
            Ok(None)
        }
        Err(other) => Err(other),
    }
}

/// One library track the collection's values go onto.
struct Target<'a> {
    writer: &'a mut Writer,
    id: &'a str,
    label: &'a str,
    /// Imported now: every differing value goes in, not only missing ones.
    new: bool,
    report: &'a mut NmlImportReport,
}

impl Target<'_> {
    /// Title, artist, album, track number, genre, label, remixer, composer
    /// (Traktor's producer), play count and year, then the rest; `MIX` and
    /// the dates Traktor keeps have nowhere to go.
    fn fill_fields(&mut self, track: &NmlTrack) -> Result<()> {
        let Some(have) = track_details(self.writer.library().connection(), self.id)? else {
            return Ok(());
        };
        self.text(TrackField::Title, &have.title, &track.title)?;
        self.text(TrackField::Artist, &have.artist, &track.artist)?;
        self.text(TrackField::Album, &have.album, &track.album)?;
        self.number(TrackField::TrackNumber, have.track_number, track.track_number)?;
        self.text(TrackField::Genre, &have.genre, &track.genre)?;
        self.text(TrackField::Label, &have.label, &track.label)?;
        self.text(TrackField::Remixer, &have.remixer, &track.remixer)?;
        self.text(TrackField::Composer, &have.composer, &track.producer)?;
        self.number(TrackField::PlayCount, have.play_count, track.play_count)?;
        self.number(TrackField::Year, have.year, u32::from(track.release_year))?;
        self.other_fields(&have, track)
    }

    /// The comment, rating, colour, key and tempo, which have writers of their own.
    fn other_fields(&mut self, have: &TrackDetails, track: &NmlTrack) -> Result<()> {
        let id = self.id;
        let comment = track.comment.trim();
        if !comment.is_empty() && self.wanted(have.comment.trim().is_empty(), have.comment != comment) {
            self.fill("comment", |writer| writer.set_comment(id, comment))?;
        }
        if track.rating > 0 && self.wanted(have.rating == 0, have.rating != track.rating) {
            self.fill("rating", |writer| writer.set_rating(id, track.rating))?;
        }
        if let Some(colour) = track.colour.and_then(rekordbox_colour) {
            let colour = colour.to_string();
            let current = have.color.trim();
            if self.wanted(matches!(current, "" | "0"), current != colour) {
                self.fill("colour", |writer| writer.set_color(id, Some(colour.as_str())))?;
            }
        }
        // `MUSICAL_KEY` first; `INFO KEY` only when it parses (Open Key's `10m` does not).
        let key = track.key.and_then(key_name).or_else(|| musickey::parse(&track.key_text).map(Key::name));
        if let Some(key) = key {
            if self.wanted(have.key.trim().is_empty(), have.key != key) {
                self.fill(&format!("key {key}"), |writer| {
                    writer.ensure_detected_key(&key)?;
                    writer.set_field(id, TrackField::Key, &key)
                })?;
            }
        }
        // Only onto a track without a tempo: analysis owns it once it has run.
        if let Some(bpm) = track.bpm.filter(|bpm| have.bpm_x100 == 0 && BPM_RANGE.contains(bpm)) {
            self.fill("BPM", |writer| writer.set_bpm_x100(id, rounded(bpm * 100.0)))?;
        }
        Ok(())
    }

    /// Whether a value the collection holds goes in: on a new track whenever
    /// it differs, on an existing one only where the library has nothing.
    fn wanted(&self, have_nothing: bool, differs: bool) -> bool {
        differs && (self.new || have_nothing)
    }

    fn text(&mut self, field: TrackField, have: &str, value: &str) -> Result<()> {
        let value = value.trim();
        if value.is_empty() || !self.wanted(have.trim().is_empty(), have != value) {
            return Ok(());
        }
        let id = self.id;
        self.fill(&format!("{field:?} {value}"), |writer| writer.set_field(id, field, value))
    }

    fn number(&mut self, field: TrackField, have: u32, value: u32) -> Result<()> {
        if value == 0 || !self.wanted(have == 0, have != value) {
            return Ok(());
        }
        let id = self.id;
        let text = value.to_string();
        self.fill(&format!("{field:?} {value}"), |writer| writer.set_field(id, field, &text))
    }

    /// One tag write, counted in `fields_filled` when it lands.
    fn fill<T>(&mut self, what: &str, action: impl FnOnce(&mut Writer) -> Result<T>) -> Result<()> {
        if self.attempt(what, action)?.is_some() {
            self.report.fields_filled += 1;
        }
        Ok(())
    }

    /// One write onto the track, through [`attempt`].
    fn attempt<T>(&mut self, what: &str, action: impl FnOnce(&mut Writer) -> Result<T>) -> Result<Option<T>> {
        let what = format!("{}: {what} not set", self.label);
        attempt(self.writer, self.report, &what, action)
    }

    /// The collection's cues and loops the track does not have yet: hot cues
    /// in slot order, then the rest by position. A cue the track already has
    /// within [`CUE_MATCH_MS`] anywhere is left out; a hot cue whose slot
    /// holds another cue becomes a memory cue.
    fn add_cues(&mut self, track: &NmlTrack, offset_ms: f64) -> Result<()> {
        let id = self.id;
        let mut marks = marks_of(self.writer.library().connection(), id)?;
        let mut order: Vec<&NmlCue> = track.cues.iter().filter(|cue| !is_auto_grid(cue)).collect();
        self.report.auto_grid_cues_skipped += track.cues.len() - order.len();
        order.sort_by(|a, b| {
            (a.hotcue.is_none(), a.hotcue).cmp(&(b.hotcue.is_none(), b.hotcue)).then(a.start_ms.total_cmp(&b.start_ms))
        });
        for cue in order {
            let in_ms = rounded(cue.start_ms - offset_ms);
            let out_ms = (cue.kind == CueKind::Loop && cue.len_ms > 0.0)
                .then(|| rounded(cue.start_ms + cue.len_ms - offset_ms))
                .filter(|out| *out > in_ms);
            let wanted = Mark { kind: 0, in_ms, out_ms };
            let there = marks.iter().any(|mark| mark.same(wanted));
            let (kind, demoted) = match cue.hotcue.filter(|slot| *slot <= 7).map(slot_kind) {
                _ if there => {
                    self.report.cues_already_there += 1;
                    continue;
                }
                Some(kind) if !marks.iter().any(|mark| mark.kind == kind) => (kind, false),
                Some(_) => (0, true),
                None => (0, false),
            };
            let what = format!("cue at {in_ms} ms");
            let added = match out_ms {
                Some(out_ms) => self.attempt(&what, |writer| writer.add_loop(id, kind, in_ms, out_ms, 0))?,
                None => self.attempt(&what, |writer| writer.add_cue(id, kind, in_ms))?,
            };
            let Some(cue_id) = added else { continue };
            marks.push(Mark { kind, in_ms, out_ms });
            if out_ms.is_some() {
                self.report.loops_added += 1;
            } else {
                self.report.cues_added += 1;
            }
            if demoted {
                self.report.hot_cues_as_memory += 1;
            }
            let name = cue_name(&cue.name);
            if !name.is_empty() {
                self.attempt("cue name", |writer| writer.set_cue_comment(&cue_id, name))?;
            }
        }
        Ok(())
    }
}

/// Traktor's own cue, named `AutoGrid` in any case, whatever its type or
/// place: Traktor writes it on the first grid marker when it analyses a
/// track and leaves it behind when the grid moves.
fn is_auto_grid(cue: &NmlCue) -> bool {
    cue.name.trim().eq_ignore_ascii_case(AUTO_GRID)
}

/// A cue already on a track.
#[derive(Debug, Clone, Copy)]
struct Mark {
    /// `djmdCue.Kind`: 0 memory, 1 to 3 and 5 to 17 hot cue slots.
    kind: u8,
    in_ms: u32,
    /// The end, for a loop.
    out_ms: Option<u32>,
}

impl Mark {
    /// Within [`CUE_MATCH_MS`] of `other`, and both a cue or both a loop.
    fn same(self, other: Self) -> bool {
        self.in_ms.abs_diff(other.in_ms) <= CUE_MATCH_MS
            && match (self.out_ms, other.out_ms) {
                (None, None) => true,
                (Some(a), Some(b)) => a.abs_diff(b) <= CUE_MATCH_MS,
                _ => false,
            }
    }
}

/// The live cues of a track. A row whose `OutMsec` is not after its
/// `InMsec` (NULL, or rekordbox's -1) is a cue point.
fn marks_of(connection: &rusqlite::Connection, content: &str) -> Result<Vec<Mark>> {
    let mut stmt = connection.prepare("SELECT Kind, InMsec, OutMsec FROM djmdCue WHERE ContentID = ?1 AND rb_local_deleted = 0")?;
    let rows = stmt.query_map(params![content], |r| {
        Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, Option<i64>>(2)?))
    })?;
    let mut marks = Vec::new();
    for row in rows {
        let (kind, in_ms, out_ms) = row?;
        let in_ms = in_ms.unwrap_or(0);
        marks.push(Mark {
            kind: kind.and_then(|kind| u8::try_from(kind).ok()).unwrap_or(u8::MAX),
            in_ms: u32::try_from(in_ms).unwrap_or(0),
            out_ms: out_ms.filter(|out| *out > in_ms).and_then(|out| u32::try_from(out).ok()),
        });
    }
    Ok(marks)
}

/// A Traktor hot cue slot, 0 to 7, as `djmdCue.Kind`: A to C are 1 to 3,
/// kind 4 is unused, so D onward sit one higher.
fn slot_kind(slot: u8) -> u8 {
    if slot < 3 {
        slot + 1
    } else {
        slot + 2
    }
}

/// A non-negative value rounded to a whole number, clamped to `u32`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to u32's range first")]
fn rounded(value: f64) -> u32 {
    value.round().clamp(0.0, f64::from(u32::MAX)) as u32
}

/// The playlist tree, walked depth first.
struct Tree<'a> {
    writer: &'a mut Writer,
    ids: &'a HashMap<String, String>,
    /// Every folder and playlist this run has used, so two same-named
    /// siblings pair off with two in the library.
    claimed: HashSet<String>,
    report: &'a mut NmlImportReport,
}

impl Tree<'_> {
    fn nodes(&mut self, nodes: &[NmlNode], parent: &str, top: bool) -> Result<()> {
        for node in nodes {
            match node {
                NmlNode::Folder { name, children } => {
                    let found = existing_node(self.writer.library(), parent, name, ATTRIBUTE_FOLDER, &self.claimed)?;
                    let id = if let Some(id) = found {
                        id
                    } else {
                        let what = format!("Folder {name}: not created, nor anything in it");
                        let created = attempt(self.writer, self.report, &what, |writer| writer.create_folder(name, parent))?;
                        let Some(id) = created else { continue };
                        self.report.folders_created += 1;
                        id
                    };
                    self.claimed.insert(id.clone());
                    self.nodes(children, &id, false)?;
                }
                NmlNode::Playlist { name, keys, .. } => {
                    if !(top && SYSTEM_PLAYLISTS.contains(&name.as_str())) {
                        self.playlist(name, keys, parent)?;
                    }
                }
                NmlNode::SmartList { name } => self.report.smart_lists_skipped.push(name.clone()),
            }
        }
        Ok(())
    }

    /// A playlist with its tracks that are in the library, in order and once
    /// each; one already standing under `parent` only gets those it lacks.
    fn playlist(&mut self, name: &str, keys: &[String], parent: &str) -> Result<()> {
        let mut seen = HashSet::new();
        let members: Vec<String> = keys
            .iter()
            .filter_map(|key| self.ids.get(&normalized_key(key)))
            .filter(|id| seen.insert(*id))
            .cloned()
            .collect();
        let found = existing_node(self.writer.library(), parent, name, ATTRIBUTE_PLAYLIST, &self.claimed)?;
        let id = if let Some(id) = found {
            id
        } else {
            let what = format!("Playlist {name}: not created");
            let created = attempt(self.writer, self.report, &what, |writer| writer.create_playlist(name, parent))?;
            let Some(id) = created else { return Ok(()) };
            self.report.playlists_created += 1;
            id
        };
        if !members.is_empty() {
            let what = format!("Playlist {name}: tracks not added");
            if let Some(added) = attempt(self.writer, self.report, &what, |writer| writer.add_tracks(&id, &members))? {
                self.report.playlist_tracks_added += added.rows;
            }
        }
        self.claimed.insert(id);
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::fixture::{self, track_id, Shape};

    #[test]
    fn a_path_that_differs_only_in_case_finds_the_track() {
        let dir = tempfile::tempdir().unwrap();
        let shape = Shape { tracks: 2, playlists: 0, tracks_per_playlist: 0, history_sessions: 0, start_usn: 1000 };
        let location = fixture::build(dir.path(), shape).unwrap();
        let writer = Writer::open(location, dir.path().join("backups")).unwrap();
        let connection = writer.library().connection();
        assert_eq!(ids_ignoring_case(connection, Path::new("/FIXTURE/Audio/TRACK001.MP3")).unwrap(), vec![track_id(1)]);
        assert_eq!(ids_ignoring_case(connection, Path::new("/fixture/audio/track009.mp3")).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn a_playlist_whose_tracks_cannot_be_added_is_reported_and_the_import_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let shape = Shape { tracks: 1, playlists: 0, tracks_per_playlist: 0, history_sessions: 0, start_usn: 1000 };
        let location = fixture::build(dir.path(), shape).unwrap();
        let mut writer = Writer::open(location, dir.path().join("backups")).unwrap();
        // "gone" names a track the library does not hold.
        let ids = HashMap::from([("gone".to_owned(), "999999".to_owned()), ("here".to_owned(), track_id(0))]);
        let nodes = [
            NmlNode::Playlist { name: "Broken".to_owned(), uuid: String::new(), keys: vec!["gone".to_owned()] },
            NmlNode::Playlist { name: "Fine".to_owned(), uuid: String::new(), keys: vec!["here".to_owned()] },
        ];
        let mut report = NmlImportReport::default();
        let mut tree = Tree { writer: &mut writer, ids: &ids, claimed: HashSet::new(), report: &mut report };
        tree.nodes(&nodes, ROOT, true).unwrap();

        assert_eq!((report.playlists_created, report.playlist_tracks_added), (2, 1));
        assert_eq!(report.skipped.len(), 1, "{:?}", report.skipped);
        assert!(report.skipped[0].starts_with("Playlist Broken: tracks not added: "), "{:?}", report.skipped);
    }
}
