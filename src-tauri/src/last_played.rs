//! Last played: when each track was last really played.
//!
//! Two sources, and the newest wins:
//!
//! - RBXport's own decks. A play counts once a track has sounded for
//!   [`QUALIFYING`] without a break on one deck ([`PlayRule`]): pausing,
//!   pressing CUE, a seek or a jump, or loading another track starts the count
//!   again. Every such play is appended to a log in the app's own state
//!   folder, never to `master.db`.
//! - The library's histories, for the rows that carry a real play time
//!   ([`real_play_times`]): rows rekordbox or a LINK player wrote as each
//!   track was played. A USB's history has no time per play (its databases
//!   store only the session and the order), so the rows an import wrote, all
//!   stamped with the moment of the import, do not count; nor do the rows
//!   RBXport's own deck recorder writes after its cumulative Playback time,
//!   which would bypass the 90-second rule.

use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use rbl_index::Library;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::state::AppState;

/// How long a track has to sound without a break before it counts as played.
pub const QUALIFYING: Duration = Duration::from_secs(90);

/// The longest gap between two looks at a deck that still counts as one
/// stretch of playback. The ticker looks ten times a second; a longer gap is
/// a machine that slept or a ticker that stopped, and nobody knows what the
/// deck did in it.
const MAX_GAP: Duration = Duration::from_secs(2);

/// The log, in the app's own state folder beside the backup settings.
pub const FILE: &str = "last-played.jsonl";

/// One deck's progress towards a play.
///
/// Wall-clock time while the deck sounds, so a tempo change neither
/// shortens nor stretches the 90 seconds. A loop going round is not a seek
/// and keeps counting: the track is still being played out loud. One play
/// per load: a track left running for ten minutes is one play, and loading
/// it again starts a new count.
#[derive(Debug, Default)]
pub struct PlayRule {
    load: u64,
    generation: u32,
    /// When the current unbroken stretch began.
    since: Option<Instant>,
    last_seen: Option<Instant>,
    counted: bool,
}

impl PlayRule {
    /// Takes one look at the deck: its installed load (0 for none), its seek
    /// identity (bumped by every load, seek, cue and jump), and whether it is
    /// sounding. True exactly once per load, on the look that completes
    /// [`QUALIFYING`] of unbroken playback.
    pub fn observe(&mut self, now: Instant, load: u64, generation: u32, sounding: bool) -> bool {
        if load != self.load {
            *self = Self { load, ..Self::default() };
        }
        let unbroken = self.generation == generation
            && self.last_seen.is_some_and(|seen| now.saturating_duration_since(seen) <= MAX_GAP);
        if !(sounding && load != 0) {
            self.since = None;
        } else if !unbroken || self.since.is_none() {
            self.since = Some(now);
        }
        self.generation = generation;
        self.last_seen = Some(now);
        if self.counted || !self.since.is_some_and(|since| now.saturating_duration_since(since) >= QUALIFYING) {
            return false;
        }
        self.counted = true;
        true
    }
}

/// Feeds a deck tick to both decks' rules, and logs whatever play one of them
/// completes. Called from the deck ticker, which runs on its own thread
/// whether or not the window is in front.
pub fn observe<R: Runtime>(app: &AppHandle<R>, player: &crate::player::Player, snapshot: &rbl_deck::Snapshot) {
    let now = Instant::now();
    let mut due: Vec<(&'static str, String, PathBuf)> = Vec::new();
    {
        let mut rules = player.plays.lock();
        let sources = player.loaded_sources.lock();
        let decks = [(rbl_deck::Deck::A, "a", &snapshot.a), (rbl_deck::Deck::B, "b", &snapshot.b)];
        for ((which, name, deck), rule) in decks.into_iter().zip(rules.iter_mut()) {
            let sounding = deck.playing && deck.loaded && deck.start_in_frames == 0;
            if !rule.observe(now, deck.load_id, deck.generation, sounding) {
                continue;
            }
            // The track the deck was given for exactly this load.
            if let Some((_, track, path)) = sources.get(&which).filter(|(load, _, _)| *load == deck.load_id) {
                due.push((name, track.clone(), path.clone()));
            }
        }
    }
    if due.is_empty() {
        return;
    }
    let Some(state) = app.try_state::<Arc<AppState>>().map(|state| Arc::clone(&state)) else { return };
    let app = app.clone();
    // A file append and a copy of the index: off the ticker's thread, which
    // also carries the meters.
    tauri::async_runtime::spawn_blocking(move || {
        for (deck, track, path) in due {
            match state.record_deck_play(&track, &path, deck, rbl_core::time::unix_millis()) {
                Ok(Some(generation)) => {
                    let _ = app.emit("library:changed", generation);
                }
                Ok(None) => {}
                Err(e) => tracing::warn!(error = %e.message, %track, "a play could not be logged for Last played"),
            }
        }
    });
}

/// One line of the log.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Entry {
    /// A play that passed the 90-second rule. `library` is the `master.db`
    /// it was played from: track ids are only unique within one.
    #[serde(rename_all = "camelCase")]
    Play { at: u64, library: PathBuf, track: String, deck: String },
    /// A `djmdSongHistory.ID` RBXport's deck recorder wrote.
    #[serde(rename_all = "camelCase")]
    OwnHistory { id: String },
}

#[derive(Debug, Default)]
struct Log {
    /// The newest own play of each track, by library.
    plays: HashMap<PathBuf, HashMap<u64, u64>>,
    own_history: HashSet<String>,
}

impl Log {
    /// Every line that parses. A line cut short by a crash does not, and is
    /// skipped; each append starts on a line of its own, so it costs only
    /// itself.
    fn read(path: &Path) -> Self {
        let mut log = Self::default();
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return log,
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "the Last played log could not be read");
                return log;
            }
        };
        let mut skipped = 0_usize;
        for line in bytes.split(|&byte| byte == b'\n').filter(|line| !line.trim_ascii().is_empty()) {
            match serde_json::from_slice(line) {
                Ok(entry) => log.apply(entry),
                Err(_) => skipped += 1,
            }
        }
        if skipped > 0 {
            tracing::warn!(skipped, path = %path.display(), "lines of the Last played log were skipped");
        }
        log
    }

    fn apply(&mut self, entry: Entry) {
        match entry {
            Entry::Play { at, library, track, .. } => {
                // Only collection tracks are logged, and their ids are numbers.
                let Ok(track) = track.parse::<u64>() else { return };
                let latest = self.plays.entry(library).or_default().entry(track).or_insert(0);
                *latest = (*latest).max(at);
            }
            Entry::OwnHistory { id } => {
                self.own_history.insert(id);
            }
        }
    }
}

/// The play log, read on first use and appended to after.
///
/// Append-only lines of JSON, one per play: about a hundred bytes each, so a
/// hundred plays a night for a year is under 4 MB, read once per launch.
pub struct LastPlayed {
    path: PathBuf,
    log: Mutex<Option<Log>>,
}

impl LastPlayed {
    pub fn new(path: PathBuf) -> Self {
        Self { path, log: Mutex::new(None) }
    }

    fn with_log<T>(&self, f: impl FnOnce(&mut Log) -> T) -> T {
        let mut log = self.log.lock();
        f(log.get_or_insert_with(|| Log::read(&self.path)))
    }

    /// Writes one line and flushes it to the disk before the caller goes on.
    fn append(&self, entry: &Entry) -> std::io::Result<()> {
        // The newline first: a line a crash cut short never swallows the next.
        let mut line = vec![b'\n'];
        serde_json::to_writer(&mut line, entry)?;
        if let Some(dir) = self.path.parent() {
            crate::durable::create_dir_all(dir)?;
        }
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&self.path)?;
        file.write_all(&line)?;
        rbl_core::durable::flush(&file)
    }

    /// Logs a play of `track` from the library at `master`, `at` milliseconds
    /// since the Unix epoch.
    pub fn append_play(&self, master: &Path, track: &str, deck: &str, at: u64) -> std::io::Result<()> {
        let entry = Entry::Play { at, library: master.to_path_buf(), track: track.to_owned(), deck: deck.to_owned() };
        self.with_log(|log| {
            self.append(&entry)?;
            log.apply(entry);
            Ok(())
        })
    }

    /// Remembers a history row RBXport's deck recorder wrote, so it never
    /// counts. Kept in memory even when the disk refuses it, which leaves
    /// only the next launch wrong.
    pub fn own_history(&self, id: &str) {
        let entry = Entry::OwnHistory { id: id.to_owned() };
        self.with_log(|log| {
            if let Err(e) = self.append(&entry) {
                tracing::warn!(error = %e, "a recorded play could not be marked as RBXport's own");
            }
            log.apply(entry);
        });
    }

    /// Sets `library`'s Last played column from its histories, read on
    /// `conn`. A history that cannot be read leaves the column unplayed
    /// rather than failing the load.
    pub fn read_history(&self, conn: &rusqlite::Connection, library: &mut Library) {
        match history_plays(conn) {
            Ok(plays) => {
                let times = self.with_log(|log| real_play_times(&plays, &log.own_history));
                library.set_last_played(library.ids.iter().map(|id| times.get(id).copied().unwrap_or(0)).collect());
            }
            Err(e) => {
                tracing::warn!(error = %e, "the histories could not be read for Last played");
                library.set_last_played(Vec::new());
            }
        }
    }

    /// Raises `library`'s Last played column to the own plays logged for
    /// the library at `master`.
    pub fn merge_own(&self, library: &mut Library, master: &Path) {
        self.with_log(|log| {
            let Some(plays) = log.plays.get(master) else { return };
            let mut values = library.last_played.clone();
            values.resize(library.len(), 0);
            let mut changed = false;
            for (id, &at) in plays {
                let Some(value) = library.row_of_id(*id).and_then(|row| values.get_mut(row as usize)) else { continue };
                if at > *value {
                    *value = at;
                    changed = true;
                }
            }
            if changed {
                library.set_last_played(values);
            }
        });
    }
}

/// One `djmdSongHistory` row, as Last played reads it.
#[derive(Debug, Clone)]
pub struct HistoryPlay {
    pub id: String,
    pub session: String,
    pub track: u64,
    /// `created_at`, when it parses with its offset.
    pub at: Option<u64>,
}

/// The live plays of live sessions, leaving out the sessions filed at the
/// top of the tree: that is where a USB import puts its sessions
/// (`import_matched_usb_history` and `import_usb_history`), while a played
/// session is filed under its year and month.
fn history_plays(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<HistoryPlay>> {
    let mut statement = conn.prepare(
        "SELECT s.ID, s.HistoryID, s.ContentID, s.created_at
         FROM djmdSongHistory AS s JOIN djmdHistory AS h ON h.ID = s.HistoryID
         WHERE s.rb_local_deleted = 0 AND h.rb_local_deleted = 0 AND h.ParentID <> ?1",
    )?;
    let rows = statement.query_map([rbl_db::write::ROOT], |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get_ref(3)?.as_str().ok().and_then(rbl_core::time::parse_millis),
        ))
    })?;
    let mut plays = Vec::new();
    for row in rows {
        let (Some(id), Some(session), Some(track), at) = row? else { continue };
        let Ok(track) = track.parse::<u64>() else { continue };
        plays.push(HistoryPlay { id, session, track, at });
    }
    Ok(plays)
}

/// The newest real play time of each track, by id.
///
/// A row counts only when it was written as the track was played: not one of
/// RBXport's own deck recorder's (`own`), and not one of several rows of a
/// session stamped with the same moment, which is how an import writes a
/// whole session at once with the time of the import.
pub fn real_play_times(plays: &[HistoryPlay], own: &HashSet<String>) -> HashMap<u64, u64> {
    let mut stamped: HashMap<(&str, u64), usize> = HashMap::new();
    for play in plays {
        if let Some(at) = play.at {
            *stamped.entry((play.session.as_str(), at)).or_default() += 1;
        }
    }
    let mut times = HashMap::new();
    for play in plays {
        let Some(at) = play.at else { continue };
        if own.contains(&play.id) || stamped.get(&(play.session.as_str(), at)).is_some_and(|&rows| rows > 1) {
            continue;
        }
        let latest = times.entry(play.track).or_insert(0);
        *latest = (*latest).max(at);
    }
    times
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use std::io::Write as _;

    const S: Duration = Duration::from_secs(1);

    /// Plays one deck for `seconds`, a look every 100 ms as the ticker does,
    /// and counts the plays.
    fn play(rule: &mut PlayRule, from: Instant, seconds: u64, load: u64, generation: u32) -> usize {
        (1..=seconds * 10)
            .filter(|step| rule.observe(from + Duration::from_millis(step * 100), load, generation, true))
            .count()
    }

    #[test]
    fn ninety_seconds_straight_is_one_play() {
        let mut rule = PlayRule::default();
        let t = Instant::now();
        assert!(!rule.observe(t, 1, 1, true));
        assert_eq!(play(&mut rule, t, 89, 1, 1), 0);
        assert!(rule.observe(t + 90 * S, 1, 1, true));
    }

    #[test]
    fn eighty_nine_seconds_then_a_pause_is_no_play() {
        let mut rule = PlayRule::default();
        let t = Instant::now();
        assert_eq!(play(&mut rule, t, 89, 1, 1), 0);
        assert!(!rule.observe(t + 89 * S + Duration::from_millis(100), 1, 1, false));
        // A loaded deck that sits paused never plays.
        assert!(!rule.observe(t + 600 * S, 1, 1, false));
    }

    #[test]
    fn a_pause_starts_the_count_again() {
        let mut rule = PlayRule::default();
        let t = Instant::now();
        assert_eq!(play(&mut rule, t, 60, 1, 1), 0);
        assert!(!rule.observe(t + 61 * S, 1, 1, false));
        // 60 + 60 is past 90, but not in one piece.
        let resumed = t + 62 * S;
        assert!(!rule.observe(resumed, 1, 1, true));
        assert_eq!(play(&mut rule, resumed, 60, 1, 1), 0);
        // A fresh 90 seconds from the resume does count.
        assert_eq!(play(&mut rule, resumed + 60 * S, 30, 1, 1), 1);
    }

    #[test]
    fn a_cue_press_breaks_the_run() {
        // CUE while playing goes back to the cue point and stops; held, it
        // plays from there. Either way the deck seeks, which bumps its
        // generation, and stopping is a pause.
        let mut rule = PlayRule::default();
        let t = Instant::now();
        assert_eq!(play(&mut rule, t, 50, 1, 1), 0);
        assert!(!rule.observe(t + 51 * S, 1, 2, false));
        assert_eq!(play(&mut rule, t + 51 * S, 50, 1, 3), 0, "a cue held and played from is a new run");
    }

    #[test]
    fn a_seek_while_playing_breaks_the_run() {
        let mut rule = PlayRule::default();
        let t = Instant::now();
        assert_eq!(play(&mut rule, t, 80, 1, 1), 0);
        // A hot cue or a beat jump: still playing, at another place.
        assert_eq!(play(&mut rule, t + 80 * S, 80, 1, 2), 0);
        assert_eq!(play(&mut rule, t + 160 * S, 20, 1, 2), 1);
    }

    #[test]
    fn loading_another_track_starts_again() {
        let mut rule = PlayRule::default();
        let t = Instant::now();
        assert_eq!(play(&mut rule, t, 80, 1, 1), 0);
        assert_eq!(play(&mut rule, t + 80 * S, 80, 2, 1), 0, "the second track's own 80 seconds");
        assert_eq!(play(&mut rule, t + 160 * S, 20, 2, 1), 1);
    }

    #[test]
    fn a_long_playback_is_one_play_per_load() {
        let mut rule = PlayRule::default();
        let t = Instant::now();
        assert_eq!(play(&mut rule, t, 600, 1, 1), 1);
        // Even after a seek and another 90 seconds of the same load.
        assert_eq!(play(&mut rule, t + 600 * S, 100, 1, 2), 0);
        // Loaded again, it can count again.
        assert_eq!(play(&mut rule, t + 700 * S, 100, 2, 1), 1);
    }

    #[test]
    fn a_tempo_change_does_not_break_the_run() {
        // Time is wall-clock and tempo moves neither the load nor the
        // generation, so the rule cannot see it: 90 seconds at any speed.
        let mut rule = PlayRule::default();
        assert_eq!(play(&mut rule, Instant::now(), 91, 1, 1), 1);
    }

    #[test]
    fn a_gap_in_the_looks_breaks_the_run() {
        // The machine slept, or the ticker stopped: nobody saw the deck.
        let mut rule = PlayRule::default();
        let t = Instant::now();
        assert_eq!(play(&mut rule, t, 50, 1, 1), 0);
        assert_eq!(play(&mut rule, t + 60 * S, 50, 1, 1), 0);
    }

    #[test]
    fn an_empty_deck_never_plays() {
        let mut rule = PlayRule::default();
        assert_eq!(play(&mut rule, Instant::now(), 200, 0, 0), 0);
    }

    fn row(id: &str, session: &str, track: u64, at: Option<u64>) -> HistoryPlay {
        HistoryPlay { id: id.to_owned(), session: session.to_owned(), track, at }
    }

    #[test]
    fn history_counts_the_newest_real_play() {
        let plays = [
            row("p1", "s1", 7, Some(1_000)),
            row("p2", "s1", 8, Some(2_000)),
            row("p3", "s2", 7, Some(5_000)),
            row("p4", "s2", 9, None),
        ];
        let times = real_play_times(&plays, &HashSet::new());
        assert_eq!(times.get(&7), Some(&5_000));
        assert_eq!(times.get(&8), Some(&2_000));
        assert_eq!(times.get(&9), None, "a stamp with no zone is no time");
    }

    #[test]
    fn history_skips_a_session_written_at_once_and_rbxports_own_rows() {
        let plays = [
            // An import: every play stamped with the moment of the import.
            row("u1", "usb", 1, Some(9_000)),
            row("u2", "usb", 2, Some(9_000)),
            row("u3", "usb", 3, Some(9_500)),
            // RBXport's deck recorder, after its cumulative Playback time.
            row("own", "today", 4, Some(8_000)),
            row("cdj", "today", 4, Some(7_000)),
        ];
        let own = HashSet::from(["own".to_owned()]);
        let times = real_play_times(&plays, &own);
        assert_eq!(times.get(&1), None);
        assert_eq!(times.get(&2), None);
        assert_eq!(times.get(&3), Some(&9_500), "a row stamped on its own still counts");
        assert_eq!(times.get(&4), Some(&7_000), "the player's play counts, RBXport's row does not");
    }

    #[test]
    fn the_log_survives_a_restart_and_a_line_cut_short() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state").join(FILE);
        let master = Path::new("/libraries/one/master.db");
        let log = LastPlayed::new(path.clone());
        log.append_play(master, "12", "a", 1_000).unwrap();
        log.append_play(master, "12", "b", 3_000).unwrap();
        log.append_play(Path::new("/libraries/two/master.db"), "12", "a", 9_000).unwrap();
        log.own_history("row-1");
        // A crash in the middle of a line, then another play.
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"\n{\"kind\":\"play\",\"at\":99").unwrap();
        log.append_play(master, "13", "a", 2_000).unwrap();

        let again = LastPlayed::new(path);
        again.with_log(|log| {
            assert_eq!(log.plays[master].get(&12), Some(&3_000), "every play is kept; the newest is shown");
            assert_eq!(log.plays[master].get(&13), Some(&2_000), "the play after the cut line is read");
            assert_eq!(log.plays[Path::new("/libraries/two/master.db")].get(&12), Some(&9_000));
            assert!(log.own_history.contains("row-1"));
        });
    }

    #[test]
    fn own_plays_raise_the_column_of_their_own_library_only() {
        let tracks: Vec<_> = (1..=3).map(|id| rbl_index::testing::TestTrack { id, ..Default::default() }).collect();
        let mut library = rbl_index::testing::library_from(&tracks);
        library.set_last_played(vec![5_000, 0, 0]);
        let dir = tempfile::tempdir().unwrap();
        let log = LastPlayed::new(dir.path().join(FILE));
        let master = Path::new("/one/master.db");
        log.append_play(master, "1", "a", 4_000).unwrap();
        log.append_play(master, "2", "a", 6_000).unwrap();
        log.append_play(Path::new("/two/master.db"), "3", "a", 7_000).unwrap();
        log.merge_own(&mut library, master);
        assert_eq!(library.last_played, vec![5_000, 6_000, 0], "the newer of history and own plays");
    }

    #[test]
    fn history_rows_are_read_from_the_library() {
        let dir = tempfile::tempdir().unwrap();
        let location = rbl_db::fixture::build(dir.path(), rbl_db::fixture::Shape::default()).unwrap();
        let mut writer = rbl_db::write::Writer::open(location.clone(), dir.path().join("backups")).unwrap();
        writer.disable_automatic_backups();
        let (_, own) = writer.record_play_row(&rbl_db::fixture::track_id(1)).unwrap();
        // Rows a millisecond apart, as plays are.
        std::thread::sleep(Duration::from_millis(5));
        writer.record_play(&rbl_db::fixture::track_id(2)).unwrap();
        drop(writer);
        let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
        let (mut library, _) = rbl_index::load(&db).unwrap();
        let log = LastPlayed::new(dir.path().join(FILE));
        log.own_history(&own);
        log.read_history(db.connection(), &mut library);
        let at = |id: u64| library.last_played[library.row_of_id(id).unwrap() as usize];
        assert_eq!(at(rbl_db::fixture::track_id(1).parse().unwrap()), 0, "RBXport's own row does not count");
        let now = rbl_core::time::unix_millis();
        let played = at(rbl_db::fixture::track_id(2).parse().unwrap());
        assert!(now.abs_diff(played) < 60_000, "a play written just now: {played} vs {now}");
        // The fixture's sessions were written whole, every row stamped alike.
        assert_eq!(at(rbl_db::fixture::track_id(3).parse().unwrap()), 0);
    }

    #[test]
    fn a_deck_play_shows_at_once_and_after_a_reload_and_a_relaunch() {
        let dir = tempfile::tempdir().unwrap();
        let location = rbl_db::fixture::build(dir.path(), rbl_db::fixture::Shape::default()).unwrap();
        let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
        let launch = || {
            let state = AppState::with_backups(dir.path().join("backups"));
            state.set_library_from_db(rbl_index::load(&db).unwrap().0, false, 0, &db).unwrap();
            state
        };
        let state = launch();
        let track = rbl_db::fixture::track_id(20);
        let path = PathBuf::from(state.library().unwrap().audio_path_of(&track).unwrap());
        let shown = |state: &AppState| {
            let library = state.library().unwrap();
            library.last_played[library.row_of(&track).unwrap() as usize]
        };
        assert_eq!(state.record_deck_play("file:/x.mp3", Path::new("/x.mp3"), "a", 5).unwrap(), None, "a loose file has no row");
        assert_eq!(
            state.record_deck_play(&track, Path::new("/somewhere/else.mp3"), "a", 5).unwrap(),
            None,
            "the id names another file than the deck played",
        );
        assert_eq!(shown(&state), 0);
        assert!(state.record_deck_play(&track, &path, "b", 1_234).unwrap().is_some());
        assert_eq!(shown(&state), 1_234);
        state.set_library_from_db(rbl_index::load(&db).unwrap().0, false, 0, &db).unwrap();
        assert_eq!(shown(&state), 1_234, "a reload reads the log again");
        assert_eq!(shown(&launch()), 1_234, "and so does the next launch");
    }
}
