//! Traktor's collection format, NML: read, written and merged.
//!
//! A `collection.nml` holds one `ENTRY` per track (its `LOCATION`, tags,
//! `TEMPO`, `MUSICAL_KEY` and `CUE_V2` cues, beat-grid markers among them)
//! and the playlist tree under `PLAYLISTS`. Facts marked [OBS] were read
//! from collections Traktor wrote; [ASSUME] marks a mapping no Traktor
//! document confirms. Positions here are Traktor's; converting from
//! rekordbox's timeline is the caller's job
//! ([`crate::mpeg::traktor_offset_ms`]).

pub mod location;
pub mod merge;
pub mod tree;

pub use location::{normalized_key, NmlLocation, PathStyle};
pub use merge::{merge, MergeError, MergeReport};
pub use tree::Element;

use crate::musickey::{self, Key, Mode};

/// NML version written by [`NmlDocument::to_nml`]: the one Traktor Pro 4 writes.
/// Traktor Pro 4 treats a version 19 collection as outdated and sets a
/// `collection_backup_outdated.nml` aside when it loads one.
pub const WRITE_VERSION: &str = "20";
/// Names Traktor gives cues it made itself; read as "no name".
pub const PLACEHOLDER_CUE_NAMES: [&str; 3] = ["n.n.", "AutoGrid", "Beat Marker"];
/// Grid markers beyond this collapse to one (dynamic-analysis noise).
pub const MAX_GRID_MARKERS: usize = 16;

/// Traktor's `INFO COLOR` for rekordbox `ColorID` 1 to 8 (Pink, Red, Orange,
/// Yellow, Green, Aqua, Blue, Purple). [ASSUME] Traktor's seven colours
/// have no aqua, so aqua and blue share one.
const TRAKTOR_COLOURS: [u8; 8] = [7, 1, 2, 3, 4, 5, 5, 6];
/// rekordbox `ColorID` for Traktor's `INFO COLOR` 1 to 7. [ASSUME] The
/// nearest rekordbox colour to each.
const REKORDBOX_COLOURS: [u8; 7] = [2, 3, 4, 5, 7, 8, 1];
/// The name a grid marker is written with.
const GRID_MARKER_NAME: &str = "Beat Marker";
/// The name an unnamed cue is written with, as Traktor does.
const UNNAMED: &str = "n.n.";
/// `CUE_V2 TYPE` of a grid marker.
const GRID_TYPE: u8 = 4;

/// What a `CUE_V2` is, other than a grid marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CueKind {
    Cue,
    FadeIn,
    FadeOut,
    Load,
    Loop,
}

impl CueKind {
    /// From `CUE_V2 TYPE`: 0 cue, 1 fade-in, 2 fade-out, 3 load, 5 loop.
    /// 4 (a grid marker) and anything else are `None`.
    pub fn from_type(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Cue),
            1 => Some(Self::FadeIn),
            2 => Some(Self::FadeOut),
            3 => Some(Self::Load),
            5 => Some(Self::Loop),
            _ => None,
        }
    }

    /// The `CUE_V2 TYPE` written for this kind.
    pub const fn type_number(self) -> u8 {
        match self {
            Self::Cue => 0,
            Self::FadeIn => 1,
            Self::FadeOut => 2,
            Self::Load => 3,
            Self::Loop => 5,
        }
    }
}

/// One cue or loop of an entry.
#[derive(Debug, Clone, PartialEq)]
pub struct NmlCue {
    /// The raw `NAME`; [`cue_name`] reads it.
    pub name: String,
    pub kind: CueKind,
    pub start_ms: f64,
    /// 0 unless a loop.
    pub len_ms: f64,
    /// `Some(0..=7)` for a hot cue; `None` for `HOTCUE="-1"`.
    pub hotcue: Option<u8>,
}

/// A beat-grid marker: a downbeat and the tempo from there on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridMarker {
    pub start_ms: f64,
    pub bpm: f64,
}

/// What the export needs from outside the index for one track.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrackTiming {
    /// On rekordbox's timeline, ascending; empty for no grid.
    pub grid: Vec<GridMarker>,
    /// [`crate::mpeg::traktor_offset_ms`]; 0 for anything but MP3.
    pub offset_ms: f64,
}

/// One track as an `ENTRY` holds it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NmlTrack {
    pub location: NmlLocation,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub track_number: u32,
    pub genre: String,
    pub label: String,
    pub comment: String,
    pub remixer: String,
    pub producer: String,
    pub mix: String,
    /// Stars, 0 to 5.
    pub rating: u8,
    /// Traktor's `INFO COLOR`, 1 to 7.
    pub colour: Option<u8>,
    /// `MUSICAL_KEY VALUE`, 0 to 23.
    pub key: Option<u8>,
    /// `INFO KEY`, as written.
    pub key_text: String,
    pub bpm: Option<f64>,
    pub grid: Vec<GridMarker>,
    pub cues: Vec<NmlCue>,
    pub play_count: u32,
    pub playtime_sec: u32,
    /// `IMPORT_DATE` as written, `YYYY/M/D`.
    pub import_date: String,
    pub release_year: u16,
    pub bitrate_bps: u32,
    pub file_size_kib: u64,
    /// `ENTRY LOCK="1"`: Traktor's analysis leaves the grid and key alone.
    pub lock: bool,
}

/// A node of the playlist tree.
#[derive(Debug, Clone, PartialEq)]
pub enum NmlNode {
    Folder { name: String, children: Vec<NmlNode> },
    /// `keys` are the tracks' `PRIMARYKEY`s, in order.
    Playlist { name: String, uuid: String, keys: Vec<String> },
    SmartList { name: String },
}

/// The tracks and playlists of a collection.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NmlDocument {
    pub tracks: Vec<NmlTrack>,
    /// The children of `$ROOT`, in order.
    pub playlists: Vec<NmlNode>,
}

/// Times written into an entry; passed in so tests are deterministic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NmlStamp {
    /// `MODIFIED_DATE`, `2026/12/13` (UTC).
    pub date: String,
    /// `MODIFIED_TIME`, seconds after UTC midnight.
    pub time: u32,
    /// `LOCK_MODIFICATION_TIME`, `2026-12-13T16:54:55` (UTC).
    pub iso: String,
}

impl NmlStamp {
    /// The moment now.
    pub fn now() -> Self {
        let now = chrono::Utc::now();
        Self {
            date: now.format("%Y/%-m/%-d").to_string(),
            time: u32::try_from(now.timestamp().rem_euclid(86_400)).unwrap_or(0),
            iso: now.format("%Y-%m-%dT%H:%M:%S").to_string(),
        }
    }
}

impl NmlDocument {
    /// `None` unless the root element is `NML` with a `COLLECTION`.
    pub fn parse(text: &str) -> Option<Self> {
        let root = tree::parse(text).filter(|root| root.name == "NML")?;
        let collection = root.child("COLLECTION")?;
        let tracks = collection.children_named("ENTRY").filter_map(track_of_entry).collect();
        let playlists = root
            .child("PLAYLISTS")
            .and_then(|lists| lists.children_named("NODE").find(|node| node.attr("NAME") == Some("$ROOT")))
            .and_then(|node| node.child("SUBNODES"))
            .map_or_else(Vec::new, nodes_of);
        Some(Self { tracks, playlists })
    }

    /// A complete document: the declaration, `NML VERSION` [`WRITE_VERSION`],
    /// `HEAD`, `COLLECTION`, `SETS`, `PLAYLISTS` under `$ROOT`
    /// and `INDEXING`. Entries are written one at a time, so a large library
    /// never exists twice in memory as a tree.
    pub fn to_nml(&self, stamp: &NmlStamp) -> String {
        let mut out = String::with_capacity(4096 + self.tracks.len() * 2048);
        out.push_str(tree::HEADER);
        out.push_str("<NML VERSION=\"");
        out.push_str(WRITE_VERSION);
        out.push_str("\">");
        let mut head = Element::new("HEAD");
        head.set_attr("COMPANY", "www.native-instruments.com");
        head.set_attr("PROGRAM", "Traktor Pro 4");
        head.write(&mut out);
        out.push_str("<COLLECTION ENTRIES=\"");
        out.push_str(&self.tracks.len().to_string());
        out.push_str("\">");
        for track in &self.tracks {
            entry_element(track, stamp).write(&mut out);
        }
        out.push_str("</COLLECTION>\n");
        let mut sets = Element::new("SETS");
        sets.set_attr("ENTRIES", "0");
        sets.write(&mut out);
        let mut playlists = Element::new("PLAYLISTS");
        playlists.children.push(root_node(&self.playlists));
        playlists.write(&mut out);
        Element::new("INDEXING").write(&mut out);
        out.push_str("</NML>\n");
        out
    }
}

/// The `ENTRY` for a track. Children in Traktor's order: `LOCATION`,
/// `ALBUM`, `MODIFICATION_INFO`, `INFO`, `TEMPO`, `MUSICAL_KEY`, then the
/// grid markers and the cues.
pub fn entry_element(track: &NmlTrack, stamp: &NmlStamp) -> Element {
    let mut entry = Element::new("ENTRY");
    entry.set_attr("MODIFIED_DATE", &stamp.date);
    entry.set_attr("MODIFIED_TIME", &stamp.time.to_string());
    if track.lock {
        entry.set_attr("LOCK", "1");
        entry.set_attr("LOCK_MODIFICATION_TIME", &stamp.iso);
    }
    set_text(&mut entry, "TITLE", &track.title);
    set_text(&mut entry, "ARTIST", &track.artist);
    entry.children.push(location_element(&track.location));
    if !track.album.is_empty() || track.track_number > 0 {
        let mut album = Element::new("ALBUM");
        set_count(&mut album, "TRACK", u64::from(track.track_number));
        set_text(&mut album, "TITLE", &track.album);
        entry.children.push(album);
    }
    let mut modification = Element::new("MODIFICATION_INFO");
    modification.set_attr("AUTHOR_TYPE", "user");
    entry.children.push(modification);
    entry.children.push(info_element(track));
    if let Some(bpm) = track.bpm {
        let mut tempo = Element::new("TEMPO");
        tempo.set_attr("BPM", &number(bpm));
        tempo.set_attr("BPM_QUALITY", "100.000000");
        entry.children.push(tempo);
    }
    if let Some(key) = track.key {
        let mut musical_key = Element::new("MUSICAL_KEY");
        musical_key.set_attr("VALUE", &key.to_string());
        entry.children.push(musical_key);
    }
    entry.children.extend(grid_elements(&track.grid));
    entry.children.extend(cue_elements(&track.cues));
    entry
}

/// The track an `ENTRY` holds; `None` when it has no `LOCATION FILE`.
/// A `CUE_V2` of `TYPE` 4 is a grid marker (its `BPM` from its `GRID`,
/// else the entry's `TEMPO`); any other is a cue, an unknown type read as
/// a plain cue. A `HOTCUE` outside 0 to 7 is a memory cue.
pub fn track_of_entry(entry: &Element) -> Option<NmlTrack> {
    let place = entry.child("LOCATION")?;
    let file = place.attr("FILE").filter(|file| !file.is_empty())?;
    let location = NmlLocation {
        volume: text(place, "VOLUME"),
        volume_id: text(place, "VOLUMEID"),
        dir: text(place, "DIR"),
        file: file.to_owned(),
    };
    let empty = Element::default();
    let album = entry.child("ALBUM").unwrap_or(&empty);
    let info = entry.child("INFO").unwrap_or(&empty);
    let bpm = entry.child("TEMPO").and_then(|tempo| real(tempo, "BPM")).filter(|bpm| *bpm > 0.0);
    let (grid, cues) = cues_of_entry(entry, bpm);
    Some(NmlTrack {
        location,
        title: text(entry, "TITLE"),
        artist: text(entry, "ARTIST"),
        album: text(album, "TITLE"),
        track_number: count(album, "TRACK"),
        genre: text(info, "GENRE"),
        label: text(info, "LABEL"),
        comment: text(info, "COMMENT"),
        remixer: text(info, "REMIXER"),
        producer: text(info, "PRODUCER"),
        mix: text(info, "MIX"),
        rating: stars(count(info, "RANKING")),
        colour: info.attr("COLOR").and_then(|colour| colour.trim().parse::<u8>().ok()).filter(|colour| (1..=7).contains(colour)),
        key: entry
            .child("MUSICAL_KEY")
            .and_then(|key| key.attr("VALUE"))
            .and_then(|value| value.trim().parse::<u8>().ok())
            .filter(|value| *value <= 23),
        key_text: text(info, "KEY"),
        bpm,
        grid,
        cues,
        play_count: count(info, "PLAYCOUNT"),
        playtime_sec: count(info, "PLAYTIME"),
        import_date: text(info, "IMPORT_DATE"),
        release_year: info
            .attr("RELEASE_DATE")
            .and_then(|date| date.split('/').next())
            .and_then(|year| year.trim().parse().ok())
            .unwrap_or(0),
        bitrate_bps: count(info, "BITRATE"),
        file_size_kib: info.attr("FILESIZE").and_then(|size| size.trim().parse().ok()).unwrap_or(0),
        lock: entry.attr("LOCK") == Some("1"),
    })
}

/// The `NODE` for a folder or playlist, with everything below it. A smart
/// list, which only a parsed document holds, is written with an empty
/// `SMARTLIST`: its query is not kept.
pub fn node_element(node: &NmlNode) -> Element {
    let mut element = Element::new("NODE");
    match node {
        NmlNode::Folder { name, children } => {
            element.set_attr("TYPE", "FOLDER");
            element.set_attr("NAME", name);
            element.children.push(subnodes(children));
        }
        NmlNode::Playlist { name, uuid, keys } => {
            element.set_attr("TYPE", "PLAYLIST");
            element.set_attr("NAME", name);
            let mut list = Element::new("PLAYLIST");
            list.set_attr("ENTRIES", &keys.len().to_string());
            list.set_attr("TYPE", "LIST");
            list.set_attr("UUID", uuid);
            list.children = keys.iter().map(String::as_str).map(playlist_entry).collect();
            element.children.push(list);
        }
        NmlNode::SmartList { name } => {
            element.set_attr("TYPE", "PLAYLIST");
            element.set_attr("NAME", name);
            element.children.push(Element::new("SMARTLIST"));
        }
    }
    element
}

/// `MUSICAL_KEY VALUE` for a key as rekordbox spells it (`Am`, `F#m`, `2A`):
/// the pitch class, C being 0, plus 12 for minor.
pub fn musical_key_value(rekordbox_name: &str) -> Option<u8> {
    let key = musickey::parse(rekordbox_name)?;
    let minor = match key.mode {
        Mode::Major => 0,
        Mode::Minor => 12,
    };
    Some(key.pitch % 12 + minor)
}

/// The key a `MUSICAL_KEY VALUE` names, spelled as rekordbox spells it; `None` past 23.
pub fn key_name(value: u8) -> Option<String> {
    let mode = if value >= 12 { Mode::Minor } else { Mode::Major };
    (value <= 23).then(|| Key { pitch: value % 12, mode }.name())
}

/// `INFO RANKING` for a star rating: 51 a star.
pub fn ranking(stars: u8) -> u32 {
    u32::from(stars.min(5)) * 51
}

/// Stars for an `INFO RANKING`, to the nearest star; other taggers write values between.
pub fn stars(ranking: u32) -> u8 {
    u8::try_from((ranking.saturating_add(25) / 51).min(5)).unwrap_or(5)
}

/// Traktor's `INFO COLOR` for a rekordbox `ColorID`; `None` for no colour.
pub fn traktor_colour(rekordbox_color_id: u8) -> Option<u8> {
    TRAKTOR_COLOURS.get(usize::from(rekordbox_color_id).checked_sub(1)?).copied()
}

/// The rekordbox `ColorID` for Traktor's `INFO COLOR`; `None` for none.
pub fn rekordbox_colour(traktor_colour: u8) -> Option<u8> {
    REKORDBOX_COLOURS.get(usize::from(traktor_colour).checked_sub(1)?).copied()
}

/// A rekordbox date (`2024-03-05`, anything after it ignored) as NML writes
/// one, `2024/3/5`; empty when it is not a date.
pub fn nml_date(rekordbox_date: &str) -> String {
    date_parts(rekordbox_date.trim()).map_or_else(String::new, |(year, month, day)| format!("{year}/{month}/{day}"))
}

/// A cue's name with Traktor's placeholders and blanks read as no name.
pub fn cue_name(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() || PLACEHOLDER_CUE_NAMES.contains(&trimmed) {
        ""
    } else {
        raw
    }
}

/// A number as NML writes one: six decimals.
pub fn number(value: f64) -> String {
    format!("{value:.6}")
}

/// `RELEASE_DATE` for a year.
pub(crate) fn release_date(year: u16) -> String {
    format!("{year}/1/1")
}

/// A playlist's `ENTRY` naming a track by its primary key.
pub(crate) fn playlist_entry(key: &str) -> Element {
    let mut primary = Element::new("PRIMARYKEY");
    primary.set_attr("TYPE", "TRACK");
    primary.set_attr("KEY", key);
    let mut entry = Element::new("ENTRY");
    entry.children.push(primary);
    entry
}

/// `NODE TYPE="FOLDER" NAME="$ROOT"` over the given nodes.
pub(crate) fn root_node(nodes: &[NmlNode]) -> Element {
    let mut root = Element::new("NODE");
    root.set_attr("TYPE", "FOLDER");
    root.set_attr("NAME", "$ROOT");
    root.children.push(subnodes(nodes));
    root
}

/// `SUBNODES COUNT` over the given nodes.
fn subnodes(nodes: &[NmlNode]) -> Element {
    let mut element = Element::new("SUBNODES");
    element.set_attr("COUNT", &nodes.len().to_string());
    element.children = nodes.iter().map(node_element).collect();
    element
}

/// One `CUE_V2 TYPE="4"` with its `GRID` per marker.
pub(crate) fn grid_elements(grid: &[GridMarker]) -> Vec<Element> {
    grid.iter()
        .map(|marker| {
            let mut element = cue_element(GRID_MARKER_NAME, GRID_TYPE, marker.start_ms, 0.0, None);
            let mut tempo = Element::new("GRID");
            tempo.set_attr("BPM", &number(marker.bpm));
            element.children.push(tempo);
            element
        })
        .collect()
}

/// The cues as `CUE_V2`s: hot cues by slot, then memory cues by position.
/// An empty name is written as Traktor's `n.n.`.
pub(crate) fn cue_elements(cues: &[NmlCue]) -> Vec<Element> {
    let mut sorted: Vec<&NmlCue> = cues.iter().collect();
    sorted.sort_by(|a, b| {
        (a.hotcue.is_none(), a.hotcue).cmp(&(b.hotcue.is_none(), b.hotcue)).then(a.start_ms.total_cmp(&b.start_ms))
    });
    sorted
        .into_iter()
        .map(|cue| {
            let name = if cue.name.trim().is_empty() { UNNAMED } else { cue.name.as_str() };
            cue_element(name, cue.kind.type_number(), cue.start_ms, cue.len_ms, cue.hotcue)
        })
        .collect()
}

fn cue_element(name: &str, kind: u8, start_ms: f64, len_ms: f64, hotcue: Option<u8>) -> Element {
    let mut element = Element::new("CUE_V2");
    element.set_attr("NAME", name);
    element.set_attr("DISPL_ORDER", "0");
    element.set_attr("TYPE", &kind.to_string());
    element.set_attr("START", &number(start_ms));
    element.set_attr("LEN", &number(len_ms));
    element.set_attr("REPEATS", "-1");
    element.set_attr("HOTCUE", &hotcue.map_or_else(|| "-1".to_owned(), |slot| slot.to_string()));
    element
}

fn location_element(location: &NmlLocation) -> Element {
    let mut element = Element::new("LOCATION");
    element.set_attr("DIR", &location.dir);
    element.set_attr("FILE", &location.file);
    element.set_attr("VOLUME", &location.volume);
    set_text(&mut element, "VOLUMEID", &location.volume_id);
    element
}

/// `INFO`, its attributes in Traktor's order, each left out when empty or 0.
fn info_element(track: &NmlTrack) -> Element {
    let mut info = Element::new("INFO");
    set_count(&mut info, "BITRATE", u64::from(track.bitrate_bps));
    set_text(&mut info, "GENRE", &track.genre);
    set_text(&mut info, "LABEL", &track.label);
    set_text(&mut info, "COMMENT", &track.comment);
    set_text(&mut info, "KEY", &track.key_text);
    set_count(&mut info, "PLAYCOUNT", u64::from(track.play_count));
    set_count(&mut info, "PLAYTIME", u64::from(track.playtime_sec));
    set_text(&mut info, "IMPORT_DATE", &track.import_date);
    if track.release_year > 0 {
        info.set_attr("RELEASE_DATE", &release_date(track.release_year));
    }
    set_count(&mut info, "FILESIZE", track.file_size_kib);
    set_count(&mut info, "RANKING", u64::from(ranking(track.rating)));
    if let Some(colour) = track.colour {
        info.set_attr("COLOR", &colour.to_string());
    }
    set_text(&mut info, "REMIXER", &track.remixer);
    set_text(&mut info, "PRODUCER", &track.producer);
    set_text(&mut info, "MIX", &track.mix);
    info
}

fn cues_of_entry(entry: &Element, bpm: Option<f64>) -> (Vec<GridMarker>, Vec<NmlCue>) {
    let mut grid = Vec::new();
    let mut cues = Vec::new();
    for element in entry.children_named("CUE_V2") {
        let kind_number = element.attr("TYPE").and_then(|kind| kind.trim().parse::<u8>().ok()).unwrap_or(0);
        let start_ms = real(element, "START").unwrap_or(0.0);
        if kind_number == GRID_TYPE {
            let marker_bpm = element.child("GRID").and_then(|tempo| real(tempo, "BPM")).filter(|value| *value > 0.0).or(bpm);
            if let Some(marker_bpm) = marker_bpm {
                grid.push(GridMarker { start_ms, bpm: marker_bpm });
            }
        } else {
            let kind = CueKind::from_type(kind_number).unwrap_or(CueKind::Cue);
            let len_ms = if kind == CueKind::Loop { real(element, "LEN").unwrap_or(0.0).max(0.0) } else { 0.0 };
            let hotcue = element.attr("HOTCUE").and_then(|slot| slot.trim().parse::<u8>().ok()).filter(|slot| *slot <= 7);
            cues.push(NmlCue { name: text(element, "NAME"), kind, start_ms, len_ms, hotcue });
        }
    }
    (grid, cues)
}

/// The folders and playlists under a `SUBNODES`; unknown node types are skipped.
fn nodes_of(subnodes: &Element) -> Vec<NmlNode> {
    subnodes
        .children_named("NODE")
        .filter_map(|node| {
            let name = text(node, "NAME");
            match node.attr("TYPE") {
                Some("FOLDER") => {
                    Some(NmlNode::Folder { name, children: node.child("SUBNODES").map_or_else(Vec::new, nodes_of) })
                }
                Some("PLAYLIST") if node.child("SMARTLIST").is_some() => Some(NmlNode::SmartList { name }),
                Some("PLAYLIST") => {
                    let list = node.child("PLAYLIST")?;
                    let keys = list
                        .children_named("ENTRY")
                        .filter_map(|entry| entry.child("PRIMARYKEY"))
                        .filter(|primary| primary.attr("TYPE") == Some("TRACK"))
                        .filter_map(|primary| primary.attr("KEY"))
                        .map(str::to_owned)
                        .collect();
                    Some(NmlNode::Playlist { name, uuid: text(list, "UUID"), keys })
                }
                _ => None,
            }
        })
        .collect()
}

fn date_parts(text: &str) -> Option<(u32, u32, u32)> {
    let digits = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = text.get(range)?;
        if part.bytes().all(|byte| byte.is_ascii_digit()) { part.parse().ok() } else { None }
    };
    let year = digits(0..4)?;
    let month = digits(5..7)?;
    let day = digits(8..10)?;
    let dashes = text.get(4..5) == Some("-") && text.get(7..8) == Some("-");
    (dashes && year > 0 && (1..=12).contains(&month) && (1..=31).contains(&day)).then_some((year, month, day))
}

fn text(element: &Element, name: &str) -> String {
    element.attr(name).map_or_else(String::new, str::to_owned)
}

fn count(element: &Element, name: &str) -> u32 {
    element.attr(name).and_then(|value| value.trim().parse().ok()).unwrap_or(0)
}

fn real(element: &Element, name: &str) -> Option<f64> {
    element.attr(name).and_then(|value| value.trim().parse::<f64>().ok()).filter(|value| value.is_finite())
}

fn set_text(element: &mut Element, name: &str, value: &str) {
    if !value.is_empty() {
        element.set_attr(name, value);
    }
}

fn set_count(element: &mut Element, name: &str, value: u64) {
    if value > 0 {
        element.set_attr(name, &value.to_string());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    pub(super) const FIXTURE: &str = include_str!("testdata/collection.nml");

    pub(super) fn stamp() -> NmlStamp {
        NmlStamp { date: "2026/12/13".to_owned(), time: 4000, iso: "2026-12-13T01:06:40".to_owned() }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    fn located(volume: &str, dir: &str, file: &str) -> NmlLocation {
        NmlLocation { volume: volume.to_owned(), volume_id: "1a2b3c4d".to_owned(), dir: dir.to_owned(), file: file.to_owned() }
    }

    #[test]
    fn a_traktor_collection_parses_into_tracks_cues_grid_and_playlists() {
        let doc = NmlDocument::parse(FIXTURE).unwrap();
        assert_eq!(doc.tracks.len(), 2);

        let first = &doc.tracks[0];
        assert_eq!(first.location, located("D:", "/:Music/:DJ/:", "eight.mp3"));
        assert_eq!((first.title.as_str(), first.artist.as_str()), ("Eight Cues", "Test & Co"));
        assert_eq!((first.album.as_str(), first.track_number), ("Album", 3));
        assert_eq!((first.genre.as_str(), first.label.as_str()), ("House", "Label"));
        assert_eq!(first.comment, "line one\nline two");
        assert_eq!((first.rating, first.colour, first.key), (4, Some(4), Some(21)));
        assert_eq!(first.key_text, "Am");
        assert_eq!((first.play_count, first.playtime_sec, first.release_year), (4, 300, 2015));
        assert_eq!((first.bitrate_bps, first.file_size_kib), (320_000, 11_720));
        assert_eq!(first.import_date, "2025/1/2");
        assert!(!first.lock);
        assert!(close(first.bpm.unwrap(), 123.999_87));
        assert_eq!(first.grid.len(), 1);
        assert!(close(first.grid[0].start_ms, 31.415_926) && close(first.grid[0].bpm, 123.999_87));

        assert_eq!(first.cues.len(), 10);
        let slots: Vec<Option<u8>> = first.cues.iter().map(|cue| cue.hotcue).collect();
        assert_eq!(slots, [Some(0), Some(1), Some(2), Some(3), Some(4), Some(5), Some(6), Some(7), None, None]);
        let kinds: Vec<CueKind> = first.cues.iter().map(|cue| cue.kind).collect();
        assert_eq!(
            kinds,
            [
                CueKind::Cue,
                CueKind::Cue,
                CueKind::FadeIn,
                CueKind::FadeOut,
                CueKind::Load,
                CueKind::Loop,
                CueKind::Cue,
                CueKind::Cue,
                CueKind::Cue,
                CueKind::Loop
            ]
        );
        assert!(close(first.cues[5].len_ms, 1_935.483_871) && close(first.cues[5].start_ms, 5000.0));
        assert!(close(first.cues[8].start_ms, 8000.0) && close(first.cues[8].len_ms, 0.0));
        assert!(close(first.cues[9].start_ms, 9000.0) && close(first.cues[9].len_ms, 3_870.967_742));
        assert_eq!(cue_name(&first.cues[0].name), "");
        assert_eq!(cue_name(&first.cues[1].name), "Drop");
        assert_eq!(cue_name(&first.cues[7].name), "VOC");

        let second = &doc.tracks[1];
        assert_eq!(second.location, located("D:", "/:Music/:DJ/:Live/:", "Beyoncé & Jay-Z — \"Crazy\" <Live>.mp3"));
        assert_eq!((second.title.as_str(), second.artist.as_str()), ("Crazy", "Beyoncé & Jay-Z"));
        assert_eq!((second.key, second.key_text.as_str()), (Some(19), "11m"));
        assert_eq!((second.bpm, second.album.as_str(), second.playtime_sec), (None, "", 200));
        assert!(second.cues.is_empty() && second.grid.is_empty());

        let warm_up = NmlNode::Playlist {
            name: "Warm up".to_owned(),
            uuid: "fedcba9876543210fedcba9876543210".to_owned(),
            keys: vec![first.location.primary_key(), second.location.primary_key()],
        };
        assert_eq!(
            doc.playlists,
            [
                NmlNode::Playlist { name: "_LOOPS".to_owned(), uuid: "0123456789abcdef0123456789abcdef".to_owned(), keys: Vec::new() },
                NmlNode::Folder { name: "Sets".to_owned(), children: vec![warm_up] },
                NmlNode::SmartList { name: "Smart".to_owned() },
                NmlNode::Playlist { name: "Empty".to_owned(), uuid: "00112233445566778899aabbccddeeff".to_owned(), keys: Vec::new() },
            ]
        );
    }

    #[test]
    fn a_document_without_a_collection_does_not_parse() {
        assert_eq!(NmlDocument::parse("<NML VERSION=\"19\"><HEAD></HEAD></NML>"), None);
        assert_eq!(NmlDocument::parse("<DJ_PLAYLISTS><COLLECTION></COLLECTION></DJ_PLAYLISTS>"), None);
        assert_eq!(NmlDocument::parse(""), None);
    }

    #[test]
    fn the_musical_key_value_is_the_pitch_class_plus_twelve_for_minor() {
        for (name, value) in [("C", 0), ("Am", 21), ("Bm", 23), ("F#m", 18), ("2A", 15), ("Ab", 8), ("A", 9), ("Abm", 20)] {
            assert_eq!(musical_key_value(name), Some(value), "{name}");
        }
        assert_eq!(musical_key_value(""), None);
        assert_eq!(musical_key_value("11m"), None, "Open Key is not read");
        assert_eq!(key_name(21).as_deref(), Some("Am"));
        assert_eq!(key_name(15).as_deref(), Some("Ebm"));
        assert_eq!(key_name(0).as_deref(), Some("C"));
        assert_eq!(key_name(24), None);
    }

    #[test]
    fn ranking_and_stars_convert_both_ways() {
        for (ranking_value, star_count) in [(255, 5), (204, 4), (153, 3), (128, 3), (102, 2), (51, 1), (0, 0), (u32::MAX, 5)] {
            assert_eq!(stars(ranking_value), star_count, "{ranking_value}");
        }
        for star_count in 0..=5 {
            assert_eq!(stars(ranking(star_count)), star_count);
        }
        assert_eq!(ranking(9), 255);
    }

    #[test]
    fn track_colours_map_both_ways() {
        let expected = [(1, 7), (2, 1), (3, 2), (4, 3), (5, 4), (6, 5), (7, 5), (8, 6)];
        for (rekordbox, traktor) in expected {
            assert_eq!(traktor_colour(rekordbox), Some(traktor), "{rekordbox}");
        }
        assert_eq!(traktor_colour(0), None);
        assert_eq!(traktor_colour(9), None);
        // Aqua and Blue share one Traktor colour; it reads back as Blue.
        for (traktor, rekordbox) in [(1, 2), (2, 3), (3, 4), (4, 5), (5, 7), (6, 8), (7, 1)] {
            assert_eq!(rekordbox_colour(traktor), Some(rekordbox), "{traktor}");
        }
        assert_eq!(rekordbox_colour(0), None);
        assert_eq!(rekordbox_colour(8), None);
    }

    #[test]
    fn placeholder_cue_names_read_as_unnamed() {
        for raw in ["n.n.", "AutoGrid", "Beat Marker", "", "  ", " n.n. "] {
            assert_eq!(cue_name(raw), "", "{raw:?}");
        }
        assert_eq!(cue_name("Drop"), "Drop");
        assert_eq!(cue_name("n.n. 2"), "n.n. 2");
    }

    #[test]
    fn dates_are_written_without_zero_padding() {
        assert_eq!(nml_date("2024-03-05"), "2024/3/5");
        assert_eq!(nml_date("2024-12-25 10:00:00"), "2024/12/25");
        for junk in ["", "2024", "2024/03/05", "2024-13-01", "2024-00-10", "abcd-01-01", "2024-1-5"] {
            assert_eq!(nml_date(junk), "", "{junk}");
        }
        assert_eq!(number(126.0), "126.000000");
    }

    #[test]
    fn an_exported_document_parses_back_to_the_same_tracks_and_playlists() {
        let name = "Beyoncé & Jay-Z — \"Crazy\" <Live>.mp3";
        let mut place = location::location_of(&format!("D:\\Music\\DJ\\Music\\{name}"), PathStyle::Windows).unwrap();
        place.volume_id = "1a2b3c4d".to_owned();
        let key = place.primary_key();
        let track = NmlTrack {
            location: place,
            title: "Crazy".to_owned(),
            artist: "Beyoncé & Jay-Z".to_owned(),
            album: "Live <2003>".to_owned(),
            track_number: 7,
            genre: "R&B".to_owned(),
            comment: "two\nlines\r\tand a tab".to_owned(),
            remixer: "Someone".to_owned(),
            mix: "Extended".to_owned(),
            rating: 3,
            colour: Some(2),
            key: Some(21),
            key_text: "Am".to_owned(),
            bpm: Some(128.0),
            grid: vec![GridMarker { start_ms: 126.0, bpm: 128.0 }, GridMarker { start_ms: 60_126.5, bpm: 127.5 }],
            cues: vec![
                NmlCue { name: "Drop".to_owned(), kind: CueKind::Cue, start_ms: 1026.0, len_ms: 0.0, hotcue: Some(0) },
                // Parsing keeps a name as written, so an unnamed cue comes back as Traktor's `n.n.`.
                NmlCue { name: "n.n.".to_owned(), kind: CueKind::Loop, start_ms: 2026.0, len_ms: 1875.0, hotcue: Some(7) },
                NmlCue { name: "n.n.".to_owned(), kind: CueKind::Cue, start_ms: 3026.25, len_ms: 0.0, hotcue: None },
            ],
            play_count: 12,
            playtime_sec: 240,
            import_date: "2024/3/5".to_owned(),
            release_year: 2003,
            bitrate_bps: 320_000,
            file_size_kib: 9_600,
            lock: true,
            ..NmlTrack::default()
        };
        let doc = NmlDocument {
            tracks: vec![track],
            playlists: vec![
                NmlNode::Folder {
                    name: "Sets & \"More\"".to_owned(),
                    children: vec![NmlNode::Playlist {
                        name: "Warm up".to_owned(),
                        uuid: "7262787472616b740000000000000001".to_owned(),
                        keys: vec![key],
                    }],
                },
                NmlNode::Folder { name: "Empty folder".to_owned(), children: Vec::new() },
            ],
        };
        let text = doc.to_nml(&stamp());
        assert!(text.starts_with(tree::HEADER));
        assert!(text.contains("<NML VERSION=\"20\"><HEAD COMPANY=\"www.native-instruments.com\" PROGRAM=\"Traktor Pro 4\"></HEAD>"));
        assert!(!text.contains("MUSICFOLDERS"));
        assert!(text.contains(
            "<ENTRY MODIFIED_DATE=\"2026/12/13\" MODIFIED_TIME=\"4000\" LOCK=\"1\" \
             LOCK_MODIFICATION_TIME=\"2026-12-13T01:06:40\" TITLE=\"Crazy\" ARTIST=\"Beyoncé &amp; Jay-Z\">"
        ));
        assert!(text.contains("KEY=\"D:/:Music/:DJ/:Music/:Beyoncé &amp; Jay-Z — &quot;Crazy&quot; &lt;Live>.mp3\""));
        assert!(text.contains(
            "<CUE_V2 NAME=\"Beat Marker\" DISPL_ORDER=\"0\" TYPE=\"4\" START=\"126.000000\" LEN=\"0.000000\" \
             REPEATS=\"-1\" HOTCUE=\"-1\"><GRID BPM=\"128.000000\"></GRID>\n</CUE_V2>\n"
        ));
        assert!(text.ends_with("</NML>\n"));
        assert_eq!(NmlDocument::parse(&text), Some(doc));

        // Traktor's own fixture survives a round trip too.
        let fixture = NmlDocument::parse(FIXTURE).unwrap();
        assert_eq!(NmlDocument::parse(&fixture.to_nml(&stamp())), Some(fixture));
    }
}
