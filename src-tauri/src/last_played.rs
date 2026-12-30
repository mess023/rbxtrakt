//! Last played: when each track was last really played.
//!
//! Two sources, and the newest wins:
//!
//! - RBXport's own decks. A play counts once a track has sounded for
//!   [`QUALIFYING`] without a break on one deck ([`PlayRule`]): pausing,
//!   pressing CUE, a hot cue, a beat jump or a scrub, or loading another
//!   track starts the count again. The play is dated when that unbroken run
//!   began. Every such play is appended to a log in the app's own data
//!   folder ([`default_path`]), never to `master.db`.
//! - The library's histories, for the rows that carry a real play time
//!   ([`real_play_times`]): rows rekordbox or a LINK player wrote as each
//!   track was played. A USB's history has no time per play (its databases
//!   store only the session and the order), so the rows an import wrote, all
//!   stamped within moments of each other, do not count; nor do the rows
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

/// The furthest a seek may land from where the playhead was heading and
/// still be a nudge that keeps the run going, in seconds of the track.
///
/// SYNC and phase lock seek too: each moves the playhead to the nearest
/// matching beat phase, so by at most half a beat, which is 0.5 s at 60 BPM
/// and 0.25 s at 120. A quarter of a second would cut the run of every
/// track under 120 BPM whose SYNC was pressed while playing. A hot cue, a
/// scrub and the jump menu's beat jumps (four beats and up, 1.33 s even at
/// 180 BPM) move further and break the run.
///
/// ponytail: distance alone cannot tell a nudge from a short jump. The
/// fixed 1/2, 1 and 2 beat jumps PERFORMANCE mode can bind to keys move
/// less than a second at most tempos and keep the run going. Upgrade path:
/// have the interface mark its SYNC and phase-lock moves (`deck_move` is
/// shared with other moves today), tolerate only those, and break on
/// every other seek.
const MAX_NUDGE: f64 = 1.0;

/// Rows of one history session written within this many milliseconds of
/// each other were written together by an import, not as tracks played: a
/// played session's rows lie a track apart.
const IMPORT_WINDOW_MS: u64 = 10_000;

/// The log's file name.
pub const FILE: &str = "last-played.jsonl";

/// Where the installed app keeps its log: its own data folder, beside the
/// grid locks (`grid.rs`), rather than the backup state folder, because it
/// is a record of its own and not part of any backup or restore. A run that
/// names its own state folder ([`rbl_backup::STATE_DIR_ENV`], as a test run
/// does) keeps it there instead, so it never reads or writes the installed
/// app's plays.
pub fn default_path() -> PathBuf {
    if std::env::var_os(rbl_backup::STATE_DIR_ENV).is_some_and(|dir| !dir.is_empty()) {
        return rbl_backup::state_dir().join(FILE);
    }
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("rbxport").join(FILE)
}

/// What the rule needs from one look at a deck.
#[derive(Debug, Clone, Copy, Default)]
pub struct Look {
    /// The installed load, 0 for none.
    pub load: u64,
    /// The seek identity, bumped by every load, seek, cue, jump and scrub.
    pub generation: u32,
    /// The playhead, in frames at `sample_rate`.
    pub position: u64,
    pub sample_rate: u32,
    /// A multiple of the track's own speed.
    pub tempo: f32,
    /// Inside a loop, which wraps back without a seek.
    pub looping: bool,
    /// The loop's length in frames, 0 for none.
    pub loop_frames: u64,
    /// Playing out loud, past any quantized start and any pre-roll silence
    /// before time zero, so neither counts toward the 90 s and the run is
    /// measured afresh from the first audible frame.
    pub sounding: bool,
}

impl Look {
    pub fn of(deck: &rbl_deck::DeckSnapshot) -> Self {
        Self {
            load: deck.load_id,
            generation: deck.generation,
            position: deck.position_frames,
            sample_rate: deck.sample_rate,
            tempo: deck.tempo,
            looping: deck.looping,
            loop_frames: deck.loop_out_frames.saturating_sub(deck.loop_in_frames),
            sounding: deck.playing && deck.loaded && deck.start_in_frames == 0 && deck.pre_roll_frames == 0,
        }
    }
}

/// One deck's progress towards a play.
///
/// Wall-clock time while the deck sounds, so a tempo change neither
/// shortens nor stretches the 90 seconds. A seek breaks the run unless it
/// lands within [`MAX_NUDGE`] of where the playhead was heading, which is
/// what SYNC and phase lock do. A loop going round is not a seek and keeps
/// counting: the track is still being played out loud. One play per load: a
/// track left running for ten minutes is one play, and loading it again
/// starts a new count.
#[derive(Debug, Default)]
pub struct PlayRule {
    load: u64,
    generation: u32,
    /// Where the playhead should be by now, in frames, had nothing moved it:
    /// carried forward at the deck's tempo between seeks, so a scrub, which
    /// seeks only as it begins and as it ends, is measured over the whole
    /// drag.
    expected: f64,
    tempo: f32,
    /// When the current unbroken run began.
    since: Option<Instant>,
    last_seen: Option<Instant>,
    counted: bool,
}

impl PlayRule {
    /// Takes one look at the deck. The start of the run, exactly once per
    /// load, on the look that completes [`QUALIFYING`] of unbroken playback.
    #[allow(clippy::cast_precision_loss, reason = "frame counts stay far below 2^52, where an f64 is exact")]
    pub fn observe(&mut self, now: Instant, look: Look) -> Option<Instant> {
        if look.load != self.load {
            *self = Self { load: look.load, ..Self::default() };
        }
        let rate = f64::from(look.sample_rate);
        let position = look.position as f64;
        let elapsed = self.last_seen.map(|seen| now.saturating_duration_since(seen));
        let heading = self.expected + elapsed.unwrap_or_default().as_secs_f64() * f64::from(self.tempo) * rate;
        let seeked = look.generation != self.generation;
        let lands_near = |target: f64| rate > 0.0 && (position - target).abs() <= MAX_NUDGE * rate;
        // Inside a loop the playhead may also have wrapped in the same tick
        // as the nudge, landing a loop length before where it was heading.
        let nudged = lands_near(heading) || (look.looping && lands_near(heading - look.loop_frames as f64));
        let unbroken = elapsed.is_some_and(|elapsed| elapsed <= MAX_GAP) && (!seeked || nudged);
        if look.sounding && look.load != 0 {
            if !unbroken || self.since.is_none() {
                self.since = Some(now);
            }
        } else {
            self.since = None;
        }
        // Measured afresh from the playhead after a seek, inside a loop and
        // when a run starts; carried forward along a run.
        // ponytail: anything that moves the playhead without a seek (a tempo
        // change between two looks, the audio clock drifting from the
        // system's) adds up in `expected` until the next seek, which then
        // lands that much further off. Tiny per look; if it ever trips
        // MAX_NUDGE, measure afresh on every look and catch a scrub by its
        // own flag instead.
        let fresh = self.since.is_none_or(|since| since == now);
        self.expected = if seeked || look.looping || fresh { position } else { heading };
        self.generation = look.generation;
        self.tempo = look.tempo;
        self.last_seen = Some(now);
        let since = self.since.filter(|since| now.saturating_duration_since(*since) >= QUALIFYING)?;
        if self.counted {
            return None;
        }
        self.counted = true;
        Some(since)
    }
}

/// A play a deck has just completed.
#[derive(Debug, PartialEq, Eq)]
pub struct Due {
    pub deck: &'static str,
    pub track: String,
    /// The file the deck was given for this load.
    pub path: PathBuf,
    /// When its unbroken run began, milliseconds since the Unix epoch.
    pub at: u64,
}

/// Feeds one tick to both decks' rules: the plays completed on it, for the
/// track each deck was given for exactly its installed load. `now` and
/// `wall` are the same moment on the monotonic and the Unix clock.
pub fn due(player: &crate::player::Player, snapshot: &rbl_deck::Snapshot, now: Instant, wall: u64) -> Vec<Due> {
    let mut rules = player.plays.lock();
    let sources = player.loaded_sources.lock();
    let decks = [(rbl_deck::Deck::A, "a", &snapshot.a), (rbl_deck::Deck::B, "b", &snapshot.b)];
    let mut due = Vec::new();
    for ((which, name, deck), rule) in decks.into_iter().zip(rules.iter_mut()) {
        let Some(since) = rule.observe(now, Look::of(deck)) else { continue };
        if let Some((_, track, path)) = sources.get(&which).filter(|(load, _, _)| *load == deck.load_id) {
            let run = u64::try_from(now.saturating_duration_since(since).as_millis()).unwrap_or(u64::MAX);
            due.push(Due { deck: name, track: track.clone(), path: path.clone(), at: wall.saturating_sub(run) });
        }
    }
    due
}

/// Logs whatever play a deck tick completes. Called from the deck ticker,
/// which runs on its own thread whether or not the window is in front.
pub fn observe<R: Runtime>(app: &AppHandle<R>, player: &crate::player::Player, snapshot: &rbl_deck::Snapshot) {
    let due = due(player, snapshot, Instant::now(), rbl_core::time::unix_millis());
    if due.is_empty() {
        return;
    }
    let Some(state) = app.try_state::<Arc<AppState>>().map(|state| Arc::clone(&state)) else { return };
    let app = app.clone();
    // A file append and a copy of the index: off the ticker's thread, which
    // also carries the meters.
    tauri::async_runtime::spawn_blocking(move || {
        for play in due {
            match state.record_deck_play(&play.track, &play.path, play.deck, play.at) {
                Ok(Some(generation)) => {
                    let _ = app.emit("library:changed", generation);
                }
                Ok(None) => {}
                Err(e) => tracing::warn!(error = %e.message, track = %play.track, "a play could not be logged for Last played"),
            }
        }
    });
}

/// One line of the log.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Entry {
    /// A play that passed the 90-second rule. Track ids are only unique
    /// within one library: `db_id` is its `DBID`, which stays with it when
    /// it moves, and `library` its `master.db`, for a library without one.
    #[serde(rename_all = "camelCase")]
    Play {
        at: u64,
        #[serde(default)]
        db_id: u64,
        library: PathBuf,
        track: String,
        deck: String,
    },
    /// A `djmdSongHistory.ID` RBXport's deck recorder wrote.
    #[serde(rename_all = "camelCase")]
    OwnHistory { id: String },
}

#[derive(Debug, Default)]
struct Log {
    /// The newest own play of each track, by the library's `DBID`.
    by_db: HashMap<u64, HashMap<u64, u64>>,
    /// The same for the plays logged without a `DBID`, by `master.db`.
    by_path: HashMap<PathBuf, HashMap<u64, u64>>,
    own_history: HashSet<String>,
}

impl Log {
    /// Every line that parses; no file is an empty log. A line cut short by
    /// a crash does not parse, and is skipped; each append starts on a line
    /// of its own, so it costs only itself.
    fn read(path: &Path) -> std::io::Result<Self> {
        let mut log = Self::default();
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(log),
            Err(e) => return Err(e),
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
        Ok(log)
    }

    fn apply(&mut self, entry: Entry) {
        match entry {
            Entry::Play { at, db_id, library, track, .. } => {
                // Only collection tracks are logged, and their ids are numbers.
                let Ok(track) = track.parse::<u64>() else { return };
                let plays = if db_id == 0 { self.by_path.entry(library).or_default() } else { self.by_db.entry(db_id).or_default() };
                let latest = plays.entry(track).or_insert(0);
                *latest = (*latest).max(at);
            }
            Entry::OwnHistory { id } => {
                self.own_history.insert(id);
            }
        }
    }

    /// The own plays of the library at `master` whose `DBID` is `db_id`
    /// (0 for none): those logged with its id, and those logged without one
    /// from its path.
    fn plays_of(&self, master: &Path, db_id: u64) -> impl Iterator<Item = (&u64, &u64)> {
        let by_db = if db_id == 0 { None } else { self.by_db.get(&db_id) };
        by_db.into_iter().chain(self.by_path.get(master)).flatten()
    }
}

/// The play log, read on first use and appended to after.
///
/// Append-only lines of JSON, one per play: about a hundred bytes each, so a
/// hundred plays a night for a year is under 4 MB, read once per launch.
pub struct LastPlayed {
    path: PathBuf,
    log: Mutex<Option<Log>>,
    /// Each library's `DBID` by its `master.db`, as last opened.
    ids: Mutex<HashMap<PathBuf, u64>>,
}

impl LastPlayed {
    pub fn new(path: PathBuf) -> Self {
        Self { path, log: Mutex::new(None), ids: Mutex::new(HashMap::new()) }
    }

    /// Runs `f` on the log, reading it first if it was not yet. A log that
    /// cannot be read is not taken for an empty one: `f` gets an empty log
    /// this time and the next use reads again.
    fn with_log<T>(&self, f: impl FnOnce(&mut Log) -> T) -> T {
        let mut cached = self.log.lock();
        if cached.is_none() {
            match Log::read(&self.path) {
                Ok(log) => *cached = Some(log),
                Err(e) => tracing::warn!(error = %e, path = %self.path.display(), "the Last played log could not be read; trying again later"),
            }
        }
        // ponytail: while the file stays unreadable, a new entry lives only
        // in this throwaway log; it shows once a later read finds it on disk.
        if let Some(log) = cached.as_mut() { f(log) } else { f(&mut Log::default()) }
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

    /// Saves `entry` and applies it. Applied even when the disk refuses it,
    /// which leaves only the next launch without it.
    fn record(&self, entry: Entry) {
        self.with_log(|log| {
            if let Err(e) = self.append(&entry) {
                tracing::warn!(error = %e, path = %self.path.display(), "an entry could not be saved to the Last played log; it holds until the app closes");
            }
            log.apply(entry);
        });
    }

    /// Notes the `DBID` of the library at `master`, read on `conn`, so its
    /// plays follow it when it moves. A library whose id cannot be read is
    /// known by its path alone.
    pub fn identify(&self, master: &Path, conn: &rusqlite::Connection) {
        let id = rbl_db::export_info::db_id(conn).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "the library's DBID could not be read for Last played");
            0
        });
        self.ids.lock().insert(master.to_path_buf(), id);
    }

    pub(crate) fn db_id_of(&self, master: &Path) -> u64 {
        self.ids.lock().get(master).copied().unwrap_or(0)
    }

    /// Logs a play of `track` from the library at `master`, `at`
    /// milliseconds since the Unix epoch.
    pub fn append_play(&self, master: &Path, track: &str, deck: &str, at: u64) {
        let db_id = self.db_id_of(master);
        self.record(Entry::Play { at, db_id, library: master.to_path_buf(), track: track.to_owned(), deck: deck.to_owned() });
    }

    /// Remembers a history row RBXport's deck recorder wrote, so it never
    /// counts.
    pub fn own_history(&self, id: &str) {
        self.record(Entry::OwnHistory { id: id.to_owned() });
    }

    /// The Last played column `library` should have: from `history`, the
    /// rows [`read_history`] read, or else from the column it has; then
    /// raised to the own plays logged for the library at `master`. `None`
    /// when that is the column it has.
    pub fn column(&self, library: &Library, master: &Path, history: Option<&[HistoryPlay]>) -> Option<Vec<u64>> {
        let db_id = self.db_id_of(master);
        self.with_log(|log| {
            let mut values: Vec<u64> = if let Some(plays) = history {
                let times = real_play_times(plays, &log.own_history);
                library.ids.iter().map(|id| times.get(id).copied().unwrap_or(0)).collect()
            } else {
                library.last_played.clone()
            };
            values.resize(library.len(), 0);
            for (&id, &at) in log.plays_of(master, db_id) {
                if let Some(value) = library.row_of_id(id).and_then(|row| values.get_mut(row as usize)) {
                    *value = (*value).max(at);
                }
            }
            // A column never set reads as never played.
            let have = library.last_played.iter().copied().chain(std::iter::repeat(0));
            (!values.iter().copied().eq(have.take(values.len()))).then_some(values)
        })
    }

    /// Gives `library` its [`Self::column`]; at most one new column, so the
    /// sort rank is built once.
    pub fn apply(&self, library: &mut Library, master: &Path, history: Option<&[HistoryPlay]>) {
        if let Some(values) = self.column(library, master, history) {
            library.set_last_played(values);
        }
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

/// The history rows on `conn` for Last played. A history that cannot be
/// read counts as none rather than failing the load.
pub fn read_history(conn: &rusqlite::Connection) -> Vec<HistoryPlay> {
    history_plays(conn).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "the histories could not be read for Last played");
        Vec::new()
    })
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
/// RBXport's own deck recorder's (`own`), and not one with another row of
/// its session stamped within [`IMPORT_WINDOW_MS`] of it, which is how an
/// import writes a whole session, at one moment or a millisecond apart.
pub fn real_play_times(plays: &[HistoryPlay], own: &HashSet<String>) -> HashMap<u64, u64> {
    let mut stamps: HashMap<&str, Vec<u64>> = HashMap::new();
    for play in plays.iter().filter(|play| !own.contains(&play.id)) {
        if let Some(at) = play.at {
            stamps.entry(play.session.as_str()).or_default().push(at);
        }
    }
    for session in stamps.values_mut() {
        session.sort_unstable();
    }
    let alone = |session: &str, at: u64| {
        stamps.get(session).is_none_or(|stamps| {
            let from = stamps.partition_point(|&stamp| stamp < at.saturating_sub(IMPORT_WINDOW_MS));
            let to = stamps.partition_point(|&stamp| stamp <= at.saturating_add(IMPORT_WINDOW_MS));
            // The row itself is the one stamp in its window.
            to.saturating_sub(from) <= 1
        })
    };
    let mut times = HashMap::new();
    for play in plays.iter().filter(|play| !own.contains(&play.id)) {
        let Some(at) = play.at.filter(|&at| alone(&play.session, at)) else { continue };
        let latest = times.entry(play.track).or_insert(0);
        *latest = (*latest).max(at);
    }
    times
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    /// The ticker's period.
    const STEP: Duration = Duration::from_millis(100);
    /// Frames a deck at normal speed moves in one step.
    const STEP_FRAMES: u64 = 4_800;
    const NO_HISTORY: &[HistoryPlay] = &[];

    /// One deck under the ticker's eye: a look every 100 ms, the playhead
    /// moving `per_step` frames while it sounds.
    struct TestDeck {
        rule: PlayRule,
        now: Instant,
        look: Look,
        per_step: u64,
        /// A loop's in and out points, in frames.
        loop_frames: Option<(u64, u64)>,
    }

    impl TestDeck {
        /// A deck that has just started playing load 1, looked at once.
        fn playing() -> Self {
            let look = Look { load: 1, generation: 1, position: 0, sample_rate: RATE, tempo: 1.0, looping: false, loop_frames: 0, sounding: true };
            let mut deck = Self { rule: PlayRule::default(), now: Instant::now(), look, per_step: STEP_FRAMES, loop_frames: None };
            assert!(deck.rule.observe(deck.now, deck.look).is_none());
            deck
        }

        /// One step on: the playhead moves, then the ticker looks.
        fn step(&mut self) -> Option<Instant> {
            self.now += STEP;
            if self.look.sounding {
                self.look.position += self.per_step;
            }
            if let Some((from, to)) = self.loop_frames.filter(|&(_, to)| self.look.position >= to) {
                self.look.position = from + (self.look.position - to);
            }
            self.rule.observe(self.now, self.look)
        }

        /// Steps for `seconds`; the plays counted.
        fn run(&mut self, seconds: u64) -> usize {
            (0..seconds * 10).filter(|_| self.step().is_some()).count()
        }

        fn play(&mut self, seconds: u64) -> usize {
            self.look.sounding = true;
            self.run(seconds)
        }

        fn pause(&mut self, seconds: u64) -> usize {
            self.look.sounding = false;
            self.run(seconds)
        }

        /// A seek of `frames` from where the playhead is, as the deck
        /// publishes one: with a new generation.
        fn seek(&mut self, frames: i64) {
            self.look.position = self.look.position.saturating_add_signed(frames);
            self.look.generation += 1;
        }

        fn load(&mut self, load: u64) {
            self.look.load = load;
            self.look.position = 0;
            self.look.generation += 1;
        }
    }

    /// The frames in `milliseconds` of the track.
    fn ms(milliseconds: i64) -> i64 {
        milliseconds * i64::from(RATE) / 1_000
    }

    #[test]
    fn ninety_seconds_straight_is_one_play() {
        let mut deck = TestDeck::playing();
        let start = deck.now;
        assert_eq!(deck.play(89), 0);
        for _ in 0..9 {
            assert_eq!(deck.step(), None, "89.9 seconds is not yet 90");
        }
        assert_eq!(deck.step(), Some(start), "the play is dated when its run began");
    }

    #[test]
    fn eighty_nine_seconds_then_a_pause_is_no_play() {
        let mut deck = TestDeck::playing();
        assert_eq!(deck.play(89), 0);
        // A loaded deck that sits paused never plays.
        assert_eq!(deck.pause(600), 0);
    }

    #[test]
    fn a_pause_starts_the_count_again() {
        let mut deck = TestDeck::playing();
        assert_eq!(deck.play(60), 0);
        assert_eq!(deck.pause(1), 0);
        // 60 + 60 is past 90, but not in one piece.
        assert_eq!(deck.play(60), 0);
        // A fresh 90 seconds from the resume does count.
        assert_eq!(deck.play(31), 1);
    }

    #[test]
    fn a_cue_press_breaks_the_run() {
        // CUE while playing goes back to the cue point and stops; held, it
        // plays from there.
        let mut deck = TestDeck::playing();
        assert_eq!(deck.play(50), 0);
        deck.seek(-ms(50_000));
        assert_eq!(deck.pause(1), 0);
        assert_eq!(deck.play(89), 0, "a cue held and played from is a new run");
    }

    #[test]
    fn a_hot_cue_or_a_beat_jump_breaks_the_run() {
        let mut deck = TestDeck::playing();
        assert_eq!(deck.play(80), 0);
        // A four-beat jump from the jump menu, at 180 BPM: 1.33 seconds.
        deck.seek(ms(1_334));
        assert_eq!(deck.play(80), 0);
        // Back four beats at 128 BPM.
        deck.seek(-ms(1_875));
        assert_eq!(deck.play(89), 0);
        // A hot cue a minute on.
        deck.seek(ms(60_000));
        assert_eq!(deck.play(89), 0);
        assert_eq!(deck.play(2), 1);
    }

    #[test]
    fn a_sync_or_phase_lock_nudge_does_not_break_the_run() {
        let mut deck = TestDeck::playing();
        assert_eq!(deck.play(30), 0);
        // SYNC pressed on a 60 BPM track: up to half a beat either way.
        deck.seek(ms(480));
        assert_eq!(deck.play(30), 0);
        deck.seek(-ms(500));
        assert_eq!(deck.play(20), 0);
        // Phase lock, ten times a second for ten seconds: small nudges that
        // add up to far more than the threshold.
        let mut plays = 0;
        for _ in 0..100 {
            deck.seek(ms(20));
            plays += usize::from(deck.step().is_some());
        }
        assert_eq!(plays + deck.play(1), 1, "90 seconds in one run");
    }

    #[test]
    fn a_scrub_breaks_the_run() {
        // A drag seeks once as it begins, from where the playhead is, and
        // once as it ends; in between the playhead follows the hand.
        let mut deck = TestDeck::playing();
        assert_eq!(deck.play(50), 0);
        deck.seek(0);
        assert_eq!(deck.play(1), 0);
        deck.per_step = STEP_FRAMES * 10;
        assert_eq!(deck.play(2), 0);
        deck.per_step = STEP_FRAMES;
        deck.seek(0);
        assert_eq!(deck.play(89), 0, "the drag moved the playhead 18 seconds further than playing would");
    }

    #[test]
    fn a_nudge_as_a_loop_wraps_does_not_break_the_run() {
        let mut deck = TestDeck::playing();
        assert_eq!(deck.play(10), 0);
        // A two-second loop from here: 20 looks a round.
        let from = deck.look.position;
        deck.loop_frames = Some((from, from + u64::from(RATE) * 2));
        deck.look.looping = true;
        deck.look.loop_frames = u64::from(RATE) * 2;
        for _ in 0..19 {
            assert_eq!(deck.step(), None);
        }
        // Phase lock nudges on the look the loop wraps.
        deck.seek(ms(20));
        assert_eq!(deck.step(), None);
        assert_eq!(deck.play(78), 1, "90 seconds in one run");
    }

    #[test]
    fn a_loop_going_round_keeps_counting() {
        let mut deck = TestDeck::playing();
        assert_eq!(deck.play(10), 0);
        // A two-second loop from here, going round 40 times.
        let from = deck.look.position;
        deck.loop_frames = Some((from, from + u64::from(RATE) * 2));
        deck.look.looping = true;
        assert_eq!(deck.play(80), 1);
    }

    #[test]
    fn loading_another_track_starts_again() {
        let mut deck = TestDeck::playing();
        assert_eq!(deck.play(80), 0);
        deck.load(2);
        assert_eq!(deck.play(80), 0, "the second track's own 80 seconds");
        assert_eq!(deck.play(20), 1);
    }

    #[test]
    fn a_long_playback_is_one_play_per_load() {
        let mut deck = TestDeck::playing();
        assert_eq!(deck.play(600), 1);
        // Even after a seek and another 90 seconds of the same load.
        deck.seek(-ms(300_000));
        assert_eq!(deck.play(100), 0);
        // Loaded again, it can count again.
        deck.load(2);
        assert_eq!(deck.play(100), 1);
    }

    #[test]
    fn a_tempo_change_does_not_break_the_run() {
        // Time is wall-clock, so 90 seconds at any speed; and a nudge is
        // measured at the speed the deck is playing.
        let mut deck = TestDeck::playing();
        assert_eq!(deck.play(30), 0);
        deck.look.tempo = 1.5;
        deck.per_step = STEP_FRAMES * 3 / 2;
        assert_eq!(deck.play(30), 0);
        deck.seek(ms(200));
        assert_eq!(deck.play(30), 1);
    }

    #[test]
    fn a_gap_in_the_looks_breaks_the_run() {
        // The machine slept, or the ticker stopped: nobody saw the deck.
        let mut deck = TestDeck::playing();
        assert_eq!(deck.play(50), 0);
        deck.now += Duration::from_secs(10);
        assert_eq!(deck.play(50), 0);
    }

    #[test]
    fn an_empty_deck_never_plays() {
        let mut deck = TestDeck::playing();
        deck.load(0);
        assert_eq!(deck.play(200), 0);
    }

    #[test]
    fn due_names_the_track_the_deck_was_given_and_when_its_run_began() {
        let player = crate::player::Player::default();
        player.loaded_sources.lock().insert(rbl_deck::Deck::A, (7, "42".to_owned(), PathBuf::from("/music/a.mp3")));
        // Deck B's receipt is for the load before the one it plays.
        player.loaded_sources.lock().insert(rbl_deck::Deck::B, (5, "43".to_owned(), PathBuf::from("/music/b.mp3")));
        let deck = |load_id: u64, position_frames: u64| rbl_deck::DeckSnapshot {
            position_frames,
            pre_roll_frames: 0,
            total_frames: u64::from(RATE) * 300,
            generation: 1,
            sample_rate: RATE,
            playing: true,
            loaded: true,
            load_id,
            tempo: 1.0,
            ramping: false,
            master_tempo: false,
            key_shift: 0,
            start_in_frames: 0,
            loop_in_frames: 0,
            loop_out_frames: 0,
            looping: false,
            played_out: false,
        };
        let start = Instant::now();
        let wall = 1_800_000_000_000;
        let mut found = Vec::new();
        for step in 0..=1_000_u64 {
            let snapshot = rbl_deck::Snapshot {
                a: deck(7, step * STEP_FRAMES),
                b: deck(6, step * STEP_FRAMES),
                sample_rate: RATE,
                crossfade: 0.5,
                automix_id: 0,
                automix_running: false,
                low_kill: [false; 2],
            };
            found.extend(due(&player, &snapshot, start + Duration::from_millis(step * 100), wall + step * 100));
        }
        assert_eq!(found, vec![Due { deck: "a", track: "42".to_owned(), path: PathBuf::from("/music/a.mp3"), at: wall }]);
    }

    fn row(id: &str, session: &str, track: u64, at: Option<u64>) -> HistoryPlay {
        HistoryPlay { id: id.to_owned(), session: session.to_owned(), track, at }
    }

    #[test]
    fn history_counts_the_newest_real_play() {
        let plays = [
            row("p1", "s1", 7, Some(1_000_000)),
            row("p2", "s1", 8, Some(1_240_000)),
            row("p3", "s2", 7, Some(5_000_000)),
            row("p4", "s2", 9, None),
        ];
        let times = real_play_times(&plays, &HashSet::new());
        assert_eq!(times.get(&7), Some(&5_000_000));
        assert_eq!(times.get(&8), Some(&1_240_000));
        assert_eq!(times.get(&9), None, "a stamp with no zone is no time");
    }

    #[test]
    fn history_skips_rows_written_together_and_rbxports_own_rows() {
        let plays = [
            // An import writing every row with the moment of the import.
            row("u1", "usb", 1, Some(9_000_000)),
            row("u2", "usb", 2, Some(9_000_000)),
            // An import writing its rows one by one, a few ms apart.
            row("v1", "usb2", 3, Some(9_000_001)),
            row("v2", "usb2", 4, Some(9_000_004)),
            row("v3", "usb2", 5, Some(9_000_009)),
            // A played session: the first two rows 20 s apart, the next minutes on.
            row("p1", "played", 6, Some(9_000_000)),
            row("p2", "played", 7, Some(9_020_000)),
            row("p3", "played", 8, Some(9_200_000)),
            // RBXport's deck recorder, after its cumulative Playback time,
            // right after the player's own row of the same track.
            row("cdj", "today", 10, Some(7_000_000)),
            row("own", "today", 10, Some(7_000_500)),
        ];
        let own = HashSet::from(["own".to_owned()]);
        let times = real_play_times(&plays, &own);
        for track in 1..=5 {
            assert_eq!(times.get(&track), None, "track {track} was imported");
        }
        assert_eq!(times.get(&6), Some(&9_000_000));
        assert_eq!(times.get(&7), Some(&9_020_000), "20 seconds apart is two plays");
        assert_eq!(times.get(&8), Some(&9_200_000));
        assert_eq!(times.get(&10), Some(&7_000_000), "the player's play counts; RBXport's row neither counts nor hides it");
    }

    #[test]
    fn the_log_survives_a_restart_and_a_line_cut_short() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state").join(FILE);
        let one = Path::new("/libraries/one/master.db");
        let two = Path::new("/libraries/two/master.db");
        let log = LastPlayed::new(path.clone());
        log.ids.lock().insert(one.to_path_buf(), 11);
        log.append_play(one, "12", "a", 1_000);
        log.append_play(one, "12", "b", 3_000);
        log.append_play(two, "12", "a", 9_000);
        log.own_history("row-1");
        // A crash in the middle of a line, then another play.
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"\n{\"kind\":\"play\",\"at\":99").unwrap();
        log.append_play(one, "13", "a", 2_000);

        let again = LastPlayed::new(path);
        again.with_log(|log| {
            assert_eq!(log.by_db[&11].get(&12), Some(&3_000), "every play is kept; the newest is shown");
            assert_eq!(log.by_db[&11].get(&13), Some(&2_000), "the play after the cut line is read");
            assert_eq!(log.by_path[two].get(&12), Some(&9_000), "a library without a DBID is known by its path");
            assert!(log.own_history.contains("row-1"));
        });
    }

    #[test]
    fn own_plays_follow_their_library_by_its_dbid() {
        let tracks: Vec<_> = (1..=3).map(|id| rbl_index::testing::TestTrack { id, ..Default::default() }).collect();
        let dir = tempfile::tempdir().unwrap();
        let log = LastPlayed::new(dir.path().join(FILE));
        let old = Path::new("/one/master.db");
        let moved = Path::new("/moved/master.db");
        // A line from before the DBID was logged: matched by its path.
        std::fs::write(dir.path().join(FILE), b"{\"kind\":\"play\",\"at\":4000,\"library\":\"/one/master.db\",\"track\":\"1\",\"deck\":\"a\"}\n").unwrap();
        log.ids.lock().insert(old.to_path_buf(), 11);
        log.append_play(old, "2", "a", 6_000);
        log.ids.lock().insert(moved.to_path_buf(), 11);
        log.append_play(moved, "3", "a", 7_000);

        let mut library = rbl_index::testing::library_from(&tracks);
        library.set_last_played(vec![5_000, 0, 0]);
        log.apply(&mut library, old, None);
        assert_eq!(library.last_played, vec![5_000, 6_000, 7_000], "the newer of history and own plays, wherever the library was");

        // Another library put in its place, with an id of its own.
        log.ids.lock().insert(old.to_path_buf(), 22);
        let mut other = rbl_index::testing::library_from(&tracks);
        log.apply(&mut other, old, Some(NO_HISTORY));
        assert_eq!(other.last_played, vec![4_000, 0, 0], "only the line without an id, by its path");
    }

    #[test]
    fn a_play_the_disk_refuses_still_shows() {
        let tracks: Vec<_> = (1..=2).map(|id| rbl_index::testing::TestTrack { id, ..Default::default() }).collect();
        let mut library = rbl_index::testing::library_from(&tracks);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let master = Path::new("/one/master.db");
        let log = LastPlayed::new(path.clone());
        log.apply(&mut library, master, Some(NO_HISTORY));
        // A folder where the file should be: every append fails.
        std::fs::create_dir_all(&path).unwrap();
        log.append_play(master, "2", "a", 6_000);
        log.apply(&mut library, master, None);
        assert_eq!(library.last_played, vec![0, 6_000]);
    }

    #[test]
    fn an_unreadable_log_is_read_again_later() {
        let tracks: Vec<_> = (1..=2).map(|id| rbl_index::testing::TestTrack { id, ..Default::default() }).collect();
        let mut library = rbl_index::testing::library_from(&tracks);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let master = Path::new("/one/master.db");
        let log = LastPlayed::new(path.clone());
        // A folder where the file should be: it cannot be read.
        std::fs::create_dir_all(&path).unwrap();
        log.apply(&mut library, master, Some(NO_HISTORY));
        // Nothing played: the column is left unset, which reads as never played.
        assert!(library.last_played.iter().all(|&at| at == 0));
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, b"{\"kind\":\"play\",\"at\":4000,\"library\":\"/one/master.db\",\"track\":\"1\",\"deck\":\"a\"}\n").unwrap();
        log.apply(&mut library, master, Some(NO_HISTORY));
        assert_eq!(library.last_played, vec![4_000, 0], "the failed read was not kept as an empty log");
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
        let history = read_history(db.connection());
        log.apply(&mut library, &db.location().master_db, Some(history.as_slice()));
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
            // An unset column reads as never played.
            library.last_played.get(library.row_of(&track).unwrap() as usize).copied().unwrap_or(0)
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
