//! rbxport's tracks and playlists written into an existing Traktor
//! collection, keeping everything Traktor owns.
//!
//! The collection is read as a tree and written back whole: Traktor's own
//! elements and attributes (`AUDIO_ID`, `LOUDNESS`, `STEMS`, `SETS`,
//! `INDEXING`, smart lists, anything unknown) come back as they were. An
//! entry rbxport also has gets rbxport's value wherever rbxport has one and
//! keeps Traktor's everywhere else. Cues merge per hot cue slot: rbxport's
//! cue takes a slot it fills, Traktor's cues in the other slots stay, and so
//! do its fade, load and other markers and its memory cues rbxport has no
//! copy of. The grid, and with it the tempo, is replaced only when rbxport
//! has one. A collection that was cut short or lost entries is refused
//! rather than written back smaller. Merging the same document twice with
//! the same stamp gives the same bytes.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use super::tree::{self, Element};
use super::{
    cue_elements, entry_element, grid_elements, node_element, normalized_key, number, playlist_entry, ranking,
    real, release_date, root_node, set_text, CueKind, NmlCue, NmlDocument, NmlNode, NmlStamp, NmlTrack, GRID_TYPE,
};

/// The name of the cue Traktor puts on its grid's first beat.
const AUTOGRID: &str = "AutoGrid";

/// The children of an `ENTRY` in Traktor's order. A missing one is inserted
/// before the first child that comes after it here; unknown children keep
/// their place.
static ENTRY_ORDER: [&str; 10] =
    ["LOCATION", "ALBUM", "MODIFICATION_INFO", "INFO", "TEMPO", "LOUDNESS", "MUSICAL_KEY", "LOOPINFO", "CUE_V2", "STEMS"];

/// What a merge changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergeReport {
    pub tracks_added: usize,
    pub tracks_updated: usize,
    pub playlists_added: usize,
    pub playlists_updated: usize,
    pub folders_added: usize,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MergeError {
    #[error("that file is not a Traktor collection")]
    NotACollection,
    /// The file ends before the collection does, or holds fewer entries than
    /// it says: writing it back would lose tracks.
    #[error("that Traktor collection is incomplete or damaged; nothing was written")]
    Incomplete,
}

/// `existing` merged with `ours`; everything else in `existing` is kept.
///
/// An entry is matched by its primary key ([`normalized_key`]), the first
/// one not yet matched; a track of ours with no match is appended, taking
/// the `VOLUMEID` the collection already uses for its volume over ours, so
/// one drive never gets two ids. A folder or playlist is matched by type and
/// exact name among its siblings; a matched playlist lists our tracks in our
/// order and then the tracks only Traktor had.
pub fn merge(existing: &str, ours: &NmlDocument, stamp: &NmlStamp) -> Result<(String, MergeReport), MergeError> {
    let (mut root, closed) =
        tree::parse_with_close(existing).filter(|(root, _)| root.name == "NML").ok_or(MergeError::NotACollection)?;
    let mut report = MergeReport::default();
    let collection = root.child_mut("COLLECTION").ok_or(MergeError::NotACollection)?;
    let declared = collection.attr("ENTRIES").and_then(|count| count.trim().parse::<usize>().ok()).unwrap_or(0);
    if !closed || collection.children_named("ENTRY").count() < declared {
        return Err(MergeError::Incomplete);
    }
    let keys = merge_tracks(collection, &ours.tracks, stamp, &mut report);
    merge_playlists(&mut root, &ours.playlists, &keys, &mut report);
    let mut out = String::with_capacity(existing.len() + ours.tracks.len() * 2048);
    out.push_str(tree::HEADER);
    root.write(&mut out);
    // The file's own line ending (Traktor on Windows writes CRLF). Attribute
    // values escape their line feeds, so every raw one ends a line.
    if existing.contains("\r\n") {
        out = out.replace('\n', "\r\n");
    }
    Ok((out, report))
}

/// Updates or appends an entry per track; gives the key each of our tracks
/// has in the collection now, by normalized key, for the playlists.
fn merge_tracks(
    collection: &mut Element,
    tracks: &[NmlTrack],
    stamp: &NmlStamp,
    report: &mut MergeReport,
) -> HashMap<String, String> {
    let mut by_key: HashMap<String, Vec<usize>> = HashMap::new();
    let mut volume_ids: HashMap<String, String> = HashMap::new();
    for (index, child) in collection.children.iter().enumerate() {
        let Some(place) = child.child("LOCATION").filter(|_| child.name == "ENTRY") else { continue };
        if let Some(id) = place.attr("VOLUMEID").filter(|id| !id.is_empty()) {
            volume_ids.entry(place.attr("VOLUME").unwrap_or("").to_owned()).or_insert_with(|| id.to_owned());
        }
        by_key.entry(normalized_key(&entry_key(place))).or_default().push(index);
    }
    let mut claimed = vec![false; collection.children.len()];
    let mut written: HashMap<String, String> = HashMap::new();
    let mut added = Vec::new();
    for track in tracks {
        let track = with_volume_id(track, &volume_ids);
        let key = track.location.primary_key();
        let normal = normalized_key(&key);
        let found = by_key
            .get(&normal)
            .and_then(|indices| indices.iter().copied().find(|&index| claimed.get(index) == Some(&false)));
        if let Some(index) = found {
            if let Some(taken) = claimed.get_mut(index) {
                *taken = true;
            }
            if let Some(entry) = collection.children.get_mut(index) {
                let actual = entry.child("LOCATION").map_or(key, entry_key);
                update_entry(entry, &track, stamp);
                written.entry(normal).or_insert(actual);
                report.tracks_updated += 1;
            }
        } else if !written.contains_key(&normal) {
            // A second track of ours on the same file would only duplicate the entry.
            added.push(entry_element(&track, stamp));
            written.insert(normal, key);
            report.tracks_added += 1;
        }
    }
    collection.children.extend(added);
    let entries = collection.children_named("ENTRY").count();
    collection.set_attr("ENTRIES", &entries.to_string());
    written
}

/// rbxport's value wherever rbxport has one; Traktor's everywhere else.
fn update_entry(entry: &mut Element, track: &NmlTrack, stamp: &NmlStamp) {
    set_text(entry, "TITLE", &track.title);
    set_text(entry, "ARTIST", &track.artist);
    entry.set_attr("MODIFIED_DATE", &stamp.date);
    entry.set_attr("MODIFIED_TIME", &stamp.time.to_string());
    if !track.album.is_empty() || track.track_number > 0 {
        let album = child_or_insert(entry, "ALBUM", after("ALBUM"));
        if track.track_number > 0 {
            album.set_attr("TRACK", &track.track_number.to_string());
        }
        set_text(album, "TITLE", &track.album);
    }
    update_info(child_or_insert(entry, "INFO", after("INFO")), track);
    // The tempo follows the grid: written only with our grid, or where
    // Traktor has none, so the two never disagree.
    if let Some(bpm) = track.bpm.filter(|_| !track.grid.is_empty() || !has_grid(entry)) {
        let tempo = child_or_insert(entry, "TEMPO", after("TEMPO"));
        tempo.set_attr("BPM", &number(bpm));
        if tempo.attr("BPM_QUALITY").is_none() {
            tempo.set_attr("BPM_QUALITY", "100.000000");
        }
    }
    if let Some(key) = track.key {
        child_or_insert(entry, "MUSICAL_KEY", after("MUSICAL_KEY")).set_attr("VALUE", &key.to_string());
    }
    replace_cues(entry, track);
    if track.lock && !track.grid.is_empty() {
        entry.set_attr("LOCK", "1");
        entry.set_attr("LOCK_MODIFICATION_TIME", &stamp.iso);
    }
}

/// `INFO`: tags rbxport has, the higher play count, the release year when it
/// differs. `IMPORT_DATE`, `BITRATE`, `FILESIZE`, `PLAYTIME`, `FLAGS` and
/// the rest stay Traktor's.
fn update_info(info: &mut Element, track: &NmlTrack) {
    let tags = [
        ("GENRE", &track.genre),
        ("LABEL", &track.label),
        ("COMMENT", &track.comment),
        ("REMIXER", &track.remixer),
        ("PRODUCER", &track.producer),
        ("MIX", &track.mix),
        ("KEY", &track.key_text),
    ];
    for (name, value) in tags {
        set_text(info, name, value);
    }
    if track.rating > 0 {
        info.set_attr("RANKING", &ranking(track.rating).to_string());
    }
    if let Some(colour) = track.colour {
        info.set_attr("COLOR", &colour.to_string());
    }
    let played = info.attr("PLAYCOUNT").and_then(|count| count.trim().parse::<u32>().ok()).unwrap_or(0);
    if track.play_count > played {
        info.set_attr("PLAYCOUNT", &track.play_count.to_string());
    }
    if track.release_year > 0 {
        let year = info
            .attr("RELEASE_DATE")
            .and_then(|date| date.split('/').next())
            .and_then(|year| year.trim().parse::<u16>().ok());
        if year != Some(track.release_year) {
            info.set_attr("RELEASE_DATE", &release_date(track.release_year));
        }
    }
}

/// The grid and the cues as one block where the first `CUE_V2` was (else
/// before `STEMS`, else last): our grid when we have one, else Traktor's;
/// the cues as [`merged_cues`] gives them when we have some, else Traktor's.
fn replace_cues(entry: &mut Element, track: &NmlTrack) {
    if track.grid.is_empty() && track.cues.is_empty() {
        return;
    }
    let first = entry.children.iter().position(|child| child.name == "CUE_V2");
    let (old, kept): (Vec<Element>, Vec<Element>) =
        std::mem::take(&mut entry.children).into_iter().partition(|child| child.name == "CUE_V2");
    entry.children = kept;
    let (old_grid, mut old_cues): (Vec<Element>, Vec<Element>) =
        old.into_iter().partition(|cue| cue_type(cue) == Some(GRID_TYPE));
    // Traktor's "AutoGrid" cue marks its grid's start: it moves with the grid.
    if let Some(marker) = track.grid.first() {
        for cue in old_cues.iter_mut().filter(|cue| cue.attr("NAME") == Some(AUTOGRID)) {
            cue.set_attr("START", &number(marker.start_ms));
        }
    }
    let mut block = if track.grid.is_empty() { old_grid } else { grid_elements(&track.grid) };
    block.extend(if track.cues.is_empty() { old_cues } else { merged_cues(old_cues, &track.cues) });
    let at = first.unwrap_or_else(|| insert_index(entry, after("CUE_V2"))).min(entry.children.len());
    entry.children.splice(at..at, block);
}

/// Traktor's cues with ours, per slot: our cue takes each hot cue slot it
/// fills. Traktor's cues and loops in other slots stay; a memory cue or loop
/// of Traktor's goes only when we have one of the same kind within a
/// millisecond. Every other marker (fade-in, fade-out, load) stays, as a
/// memory marker when we fill its slot. Hot cues by slot, then memory cues
/// by position; an equal pair keeps its order, so a second merge changes
/// nothing.
fn merged_cues(old: Vec<Element>, ours: &[NmlCue]) -> Vec<Element> {
    let fills = |slot: u8| ours.iter().any(|cue| cue.hotcue == Some(slot));
    let mut cues: Vec<Element> = old
        .into_iter()
        .filter_map(|mut cue| {
            let slot = hot_slot(&cue);
            match cue_type(&cue) {
                Some(kind @ (0 | 5)) => {
                    let replaced = slot.map_or_else(
                        || {
                            let start = real(&cue, "START");
                            ours.iter().any(|our| {
                                our.hotcue.is_none()
                                    && (our.kind == CueKind::Loop) == (kind == 5)
                                    && start.is_some_and(|start| (our.start_ms - start).abs() <= 1.0)
                            })
                        },
                        fills,
                    );
                    (!replaced).then_some(cue)
                }
                _ => {
                    if slot.is_some_and(fills) {
                        cue.set_attr("HOTCUE", "-1");
                    }
                    Some(cue)
                }
            }
        })
        .collect();
    cues.extend(cue_elements(ours));
    cues.sort_by(cue_order);
    cues
}

/// Hot cues by slot, then memory cues; each by position.
fn cue_order(left: &Element, right: &Element) -> Ordering {
    let left_slot = hot_slot(left);
    let right_slot = hot_slot(right);
    let left_start = real(left, "START").unwrap_or(0.0);
    let right_start = real(right, "START").unwrap_or(0.0);
    (left_slot.is_none(), left_slot).cmp(&(right_slot.is_none(), right_slot)).then(left_start.total_cmp(&right_start))
}

/// `CUE_V2 TYPE`.
fn cue_type(cue: &Element) -> Option<u8> {
    cue.attr("TYPE").and_then(|kind| kind.trim().parse::<u8>().ok())
}

/// `CUE_V2 HOTCUE` when it names a slot; `None` for a memory cue (`-1`).
fn hot_slot(cue: &Element) -> Option<u8> {
    cue.attr("HOTCUE").and_then(|slot| slot.trim().parse::<u8>().ok())
}

/// Whether the entry has a grid marker.
fn has_grid(entry: &Element) -> bool {
    entry.children_named("CUE_V2").any(|cue| cue_type(cue) == Some(GRID_TYPE))
}

/// Ensures `PLAYLISTS/NODE[$ROOT]/SUBNODES` and merges ours into it.
fn merge_playlists(root: &mut Element, ours: &[NmlNode], keys: &HashMap<String, String>, report: &mut MergeReport) {
    let ours = with_collection_keys(ours, keys);
    let lists = child_or_insert(root, "PLAYLISTS", &["INDEXING", "SORTING_ORDER"]);
    let index = lists
        .children
        .iter()
        .position(|node| node.name == "NODE" && node.attr("NAME") == Some("$ROOT"))
        .unwrap_or_else(|| {
            lists.children.push(root_node(&[]));
            lists.children.len() - 1
        });
    let Some(top) = lists.children.get_mut(index) else { return };
    merge_nodes(child_or_insert(top, "SUBNODES", &[]), &ours, report);
}

fn merge_nodes(subnodes: &mut Element, ours: &[NmlNode], report: &mut MergeReport) {
    let mut claimed = vec![false; subnodes.children.len()];
    for node in ours {
        let found = match node {
            NmlNode::Folder { name, .. } => find_node(subnodes, &claimed, "FOLDER", name),
            NmlNode::Playlist { name, .. } => find_node(subnodes, &claimed, "PLAYLIST", name),
            NmlNode::SmartList { .. } => continue,
        };
        let Some(index) = found else {
            subnodes.children.push(node_element(node));
            count_added(node, report);
            continue;
        };
        if let Some(taken) = claimed.get_mut(index) {
            *taken = true;
        }
        let Some(existing) = subnodes.children.get_mut(index) else { continue };
        match node {
            NmlNode::Folder { children, .. } => merge_nodes(child_or_insert(existing, "SUBNODES", &[]), children, report),
            NmlNode::Playlist { keys, .. } => {
                if merge_entries(existing, keys) {
                    report.playlists_updated += 1;
                }
            }
            NmlNode::SmartList { .. } => {}
        }
    }
    let count = subnodes.children_named("NODE").count();
    subnodes.set_attr("COUNT", &count.to_string());
}

/// The first sibling not yet matched with this `TYPE` and exact `NAME`; a
/// smart list never matches a playlist.
fn find_node(subnodes: &Element, claimed: &[bool], kind: &str, name: &str) -> Option<usize> {
    subnodes.children.iter().zip(claimed).position(|(node, taken)| {
        !taken
            && node.name == "NODE"
            && node.attr("TYPE") == Some(kind)
            && node.attr("NAME") == Some(name)
            && node.child("SMARTLIST").is_none()
    })
}

/// Our tracks in our order (once each), then the ones only Traktor listed.
/// Whether the list changed.
fn merge_entries(node: &mut Element, keys: &[String]) -> bool {
    let list = child_or_insert(node, "PLAYLIST", &[]);
    let mut ours_seen = HashSet::new();
    let ours: Vec<&str> = keys.iter().map(String::as_str).filter(|key| ours_seen.insert(normalized_key(key))).collect();
    let old = std::mem::take(&mut list.children);
    let mut merged: Vec<Element> = old.iter().filter(|child| child.name != "ENTRY").cloned().collect();
    merged.extend(ours.iter().copied().map(playlist_entry));
    merged.extend(
        old.iter()
            .filter(|child| {
                child.name == "ENTRY" && !playlist_key(child).is_some_and(|key| ours_seen.contains(&normalized_key(key)))
            })
            .cloned(),
    );
    let changed = merged != old;
    let entries = merged.iter().filter(|child| child.name == "ENTRY").count();
    list.children = merged;
    list.set_attr("ENTRIES", &entries.to_string());
    changed
}

fn count_added(node: &NmlNode, report: &mut MergeReport) {
    match node {
        NmlNode::Folder { children, .. } => {
            report.folders_added += 1;
            for child in children {
                count_added(child, report);
            }
        }
        NmlNode::Playlist { .. } => report.playlists_added += 1,
        NmlNode::SmartList { .. } => {}
    }
}

/// Our playlists with each key spelled as the collection's entry spells it.
fn with_collection_keys(nodes: &[NmlNode], keys: &HashMap<String, String>) -> Vec<NmlNode> {
    nodes
        .iter()
        .map(|node| match node {
            NmlNode::Folder { name, children } => {
                NmlNode::Folder { name: name.clone(), children: with_collection_keys(children, keys) }
            }
            NmlNode::Playlist { name, uuid, keys: members } => NmlNode::Playlist {
                name: name.clone(),
                uuid: uuid.clone(),
                keys: members
                    .iter()
                    .map(|key| keys.get(&normalized_key(key)).cloned().unwrap_or_else(|| key.clone()))
                    .collect(),
            },
            NmlNode::SmartList { name } => NmlNode::SmartList { name: name.clone() },
        })
        .collect()
}

/// The track with the `VOLUMEID` the collection already uses for its volume;
/// ours only where the collection has none for it.
fn with_volume_id<'a>(track: &'a NmlTrack, volume_ids: &HashMap<String, String>) -> Cow<'a, NmlTrack> {
    match volume_ids.get(&track.location.volume) {
        Some(id) if id != &track.location.volume_id => {
            let mut owned = track.clone();
            owned.location.volume_id.clone_from(id);
            Cow::Owned(owned)
        }
        _ => Cow::Borrowed(track),
    }
}

/// `VOLUME + DIR + FILE` of a `LOCATION`.
fn entry_key(place: &Element) -> String {
    let mut key = String::new();
    for part in ["VOLUME", "DIR", "FILE"] {
        key.push_str(place.attr(part).unwrap_or(""));
    }
    key
}

/// The `PRIMARYKEY KEY` of a playlist `ENTRY`.
fn playlist_key(entry: &Element) -> Option<&str> {
    entry.child("PRIMARYKEY").and_then(|primary| primary.attr("KEY"))
}

/// The children an `ENTRY` child comes before.
fn after(name: &str) -> &'static [&'static str] {
    ENTRY_ORDER
        .iter()
        .position(|known| *known == name)
        .and_then(|rank| ENTRY_ORDER.get(rank + 1..))
        .unwrap_or_default()
}

/// Where a new child goes: before the first child named in `before`, else last.
fn insert_index(parent: &Element, before: &[&str]) -> usize {
    parent.children.iter().position(|child| before.contains(&child.name.as_str())).unwrap_or(parent.children.len())
}

/// The first child with this name, inserted (empty) where it belongs when missing.
fn child_or_insert<'a>(parent: &'a mut Element, name: &str, before: &[&str]) -> &'a mut Element {
    let at = if let Some(at) = parent.children.iter().position(|child| child.name == name) {
        at
    } else {
        let at = insert_index(parent, before);
        parent.children.insert(at, Element::new(name));
        at
    };
    &mut parent.children[at]
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::nml::tests::{stamp, FIXTURE};
    use crate::nml::{GridMarker, NmlLocation};

    const EIGHT: &str = "D:/:Music/:DJ/:eight.mp3";
    const CRAZY: &str = "D:/:Music/:DJ/:Live/:Beyoncé & Jay-Z — \"Crazy\" <Live>.mp3";

    /// The fixture as the tree writes it: line feeds, and `>` unescaped.
    fn canonical_fixture() -> String {
        FIXTURE.replace("\r\n", "\n").replace("&gt;", ">")
    }

    fn track(dir: &str, file: &str) -> NmlTrack {
        NmlTrack {
            location: NmlLocation { volume: "D:".to_owned(), volume_id: String::new(), dir: dir.to_owned(), file: file.to_owned() },
            ..NmlTrack::default()
        }
    }

    fn eight() -> NmlTrack {
        track("/:Music/:DJ/:", "eight.mp3")
    }

    fn merged(ours: &NmlDocument) -> (String, MergeReport, NmlDocument) {
        let (text, report) = merge(FIXTURE, ours, &stamp()).unwrap();
        let parsed = NmlDocument::parse(&text).unwrap();
        (text, report, parsed)
    }

    fn entry_of<'a>(root: &'a Element, file: &str) -> &'a Element {
        root.child("COLLECTION")
            .unwrap()
            .children_named("ENTRY")
            .find(|entry| entry.child("LOCATION").and_then(|place| place.attr("FILE")) == Some(file))
            .unwrap()
    }

    #[test]
    fn merging_keeps_everything_traktor_owns() {
        // Nothing of ours: the collection comes back as Traktor wrote it.
        let (text, report) = merge(FIXTURE, &NmlDocument::default(), &stamp()).unwrap();
        assert_eq!(text, canonical_fixture());
        assert_eq!(report, MergeReport::default());

        // A tag of ours on an entry leaves the rest of it, and the file, alone.
        let ours = NmlDocument { tracks: vec![NmlTrack { title: "Renamed".to_owned(), ..eight() }], playlists: Vec::new() };
        let (text, report, _) = merged(&ours);
        assert_eq!(report.tracks_updated, 1);
        for kept in [
            "<NML VERSION=\"20\"><HEAD COMPANY=\"www.native-instruments.com\" PROGRAM=\"Traktor Pro 4\"></HEAD>\n",
            "AUDIO_ID=\"AQID\" TITLE=\"Renamed\"",
            "<LOUDNESS PEAK_DB=\"-0.500000\" PERCEIVED_DB=\"3.000000\" ANALYZED_DB=\"3.000000\"></LOUDNESS>\n",
            "<STEMS STEMS=\"x\"></STEMS>\n</ENTRY>\n",
            "UNKNOWN_ATTR=\"kept\"",
            "PLAYTIME_FLOAT=\"299.500000\" IMPORT_DATE=\"2025/1/2\" RELEASE_DATE=\"2015/1/1\" FLAGS=\"12\"",
            "<SETS ENTRIES=\"0\"></SETS>\n",
            "<NODE TYPE=\"PLAYLIST\" NAME=\"_LOOPS\">",
            "<SMARTLIST UUID=\"aa\"><SEARCH_EXPRESSION VERSION=\"1\" QUERY=\"$BPM > 120\"></SEARCH_EXPRESSION>\n",
            "<INDEXING><SORTING_INFO PATH=\"$COLLECTION\"><CRITERIA ATTRIBUTE=\"4\" DIRECTION=\"1\"></CRITERIA>\n",
            "<CUE_V2 NAME=\"AutoGrid\" DISPL_ORDER=\"0\" TYPE=\"4\" START=\"31.415926\"",
            "TYPE=\"0\" START=\"31.415926\" LEN=\"0.000000\" REPEATS=\"-1\" HOTCUE=\"0\" COLOR=\"#FFFFFF\"",
        ] {
            assert!(text.contains(kept), "{kept}");
        }
        let unchanged = canonical_fixture().replace("MODIFIED_TIME=\"4000\" AUDIO_ID=\"AQID\" TITLE=\"Eight Cues\"", "MODIFIED_TIME=\"4000\" AUDIO_ID=\"AQID\" TITLE=\"Renamed\"");
        assert_eq!(text, unchanged);
    }

    #[test]
    fn merging_updates_an_existing_entry_without_erasing_its_values() {
        let ours = NmlDocument {
            tracks: vec![NmlTrack {
                title: "New Title".to_owned(),
                genre: "Techno".to_owned(),
                rating: 5,
                colour: Some(1),
                key: Some(9),
                key_text: "A".to_owned(),
                bpm: Some(125.0),
                play_count: 2,
                release_year: 2015,
                ..eight()
            }],
            playlists: Vec::new(),
        };
        let (text, report, doc) = merged(&ours);
        assert_eq!(report, MergeReport { tracks_updated: 1, ..MergeReport::default() });
        let updated = &doc.tracks[0];
        assert_eq!((updated.title.as_str(), updated.artist.as_str()), ("New Title", "Test & Co"));
        assert_eq!((updated.genre.as_str(), updated.label.as_str()), ("Techno", "Label"));
        assert_eq!(updated.comment, "line one\nline two");
        assert_eq!((updated.rating, updated.colour, updated.key, updated.key_text.as_str()), (5, Some(1), Some(9), "A"));
        assert_eq!(updated.bpm, Some(123.999_87), "Traktor's grid stays, so its tempo does too");
        assert_eq!(updated.play_count, 4, "the higher play count is kept");
        assert_eq!((updated.release_year, updated.import_date.as_str(), updated.file_size_kib), (2015, "2025/1/2", 11_720));
        assert_eq!((updated.album.as_str(), updated.track_number), ("Album", 3));
        assert!(text.contains("<TEMPO BPM=\"123.999870\" BPM_QUALITY=\"100.000000\"></TEMPO>\n"));
        assert!(text.contains("RELEASE_DATE=\"2015/1/1\""));
        assert!(text.contains("<ENTRY MODIFIED_DATE=\"2026/12/13\" MODIFIED_TIME=\"4000\" AUDIO_ID=\"AQID\" TITLE=\"New Title\""));
        // Traktor's cues and grid stay, since rbxport sent none.
        assert_eq!((updated.cues.len(), updated.grid.len()), (10, 1));

        // An entry missing an element gets it in Traktor's place for it; with
        // no grid in Traktor, our tempo is written.
        let crazy = track("/:Music/:DJ/:Live/:", "Beyoncé & Jay-Z — \"Crazy\" <Live>.mp3");
        let ours = NmlDocument { tracks: vec![NmlTrack { album: "Live".to_owned(), bpm: Some(90.0), ..crazy }], playlists: Vec::new() };
        let (text, _, _) = merged(&ours);
        let root = tree::parse(&text).unwrap();
        let names: Vec<&str> = entry_of(&root, "Beyoncé & Jay-Z — \"Crazy\" <Live>.mp3").children.iter().map(|child| child.name.as_str()).collect();
        assert_eq!(names, ["LOCATION", "ALBUM", "MODIFICATION_INFO", "INFO", "TEMPO", "MUSICAL_KEY"]);
        assert!(text.contains("<TEMPO BPM=\"90.000000\" BPM_QUALITY=\"100.000000\"></TEMPO>\n"));
    }

    #[test]
    fn merging_replaces_a_filled_slot_and_the_grid_only_when_rbxport_has_one() {
        let cue = NmlCue { name: "Intro".to_owned(), kind: CueKind::Cue, start_ms: 500.0, len_ms: 0.0, hotcue: Some(0) };
        let ours = NmlDocument { tracks: vec![NmlTrack { cues: vec![cue.clone()], ..eight() }], playlists: Vec::new() };
        let (text, _, doc) = merged(&ours);
        assert_eq!(doc.tracks[0].cues.len(), 10, "slot A is ours; Traktor's other nine cues stay");
        assert_eq!(doc.tracks[0].cues[0], cue);
        assert!(!text.contains("TYPE=\"0\" START=\"31.415926\""), "Traktor's cue in slot A is replaced");
        assert_eq!(doc.tracks[0].grid.len(), 1, "Traktor's grid stays");
        assert!(!doc.tracks[0].lock);
        let root = tree::parse(&text).unwrap();
        let names: Vec<&str> = entry_of(&root, "eight.mp3").children.iter().map(|child| child.name.as_str()).collect();
        let mut expected = vec!["LOCATION", "ALBUM", "MODIFICATION_INFO", "INFO", "TEMPO", "LOUDNESS", "MUSICAL_KEY"];
        expected.extend(["CUE_V2"; 11]);
        expected.push("STEMS");
        assert_eq!(names, expected);

        let grid = vec![GridMarker { start_ms: 57.0, bpm: 124.0 }];
        let ours =
            NmlDocument { tracks: vec![NmlTrack { grid: grid.clone(), bpm: Some(124.0), lock: true, ..eight() }], playlists: Vec::new() };
        let (text, _, doc) = merged(&ours);
        assert_eq!(doc.tracks[0].grid, grid);
        assert_eq!(doc.tracks[0].bpm, Some(124.0), "the tempo goes with our grid");
        assert_eq!(doc.tracks[0].cues.len(), 10, "Traktor's cues stay");
        assert!(doc.tracks[0].lock);
        assert!(text.contains("LOCK=\"1\" LOCK_MODIFICATION_TIME=\"2026-12-13T01:06:40\""));
    }

    #[test]
    fn traktors_autogrid_cue_moves_with_our_grid() {
        let grid = vec![GridMarker { start_ms: 57.0, bpm: 124.0 }];
        let drop_cue = NmlCue { name: "Drop".to_owned(), kind: CueKind::Cue, start_ms: 1000.0, len_ms: 0.0, hotcue: Some(1) };
        for cues in [Vec::new(), vec![drop_cue]] {
            let ours = NmlDocument { tracks: vec![NmlTrack { grid: grid.clone(), cues, ..eight() }], playlists: Vec::new() };
            let (text, _, doc) = merged(&ours);
            assert!(text.contains(
                "<CUE_V2 NAME=\"AutoGrid\" DISPL_ORDER=\"0\" TYPE=\"0\" START=\"57.000000\" LEN=\"0.000000\" REPEATS=\"-1\" HOTCUE=\"0\" COLOR=\"#FFFFFF\">"
            ));
            assert!(!text.contains("START=\"31.415926\""), "neither Traktor's grid nor its AutoGrid cue stays at the old start");
            assert!(doc.tracks[0].cues.iter().any(|cue| cue.hotcue == Some(0) && (cue.start_ms - 57.0).abs() < 1e-6));
            assert_eq!(merge(&text, &ours, &stamp()).unwrap().0, text, "a second merge changes nothing");
        }
    }

    #[test]
    fn merging_keeps_the_collections_line_endings() {
        let lf = canonical_fixture();
        let crlf = lf.replace('\n', "\r\n");
        for source in [&lf, &crlf] {
            let (text, _) = merge(source, &NmlDocument::default(), &stamp()).unwrap();
            assert_eq!(&text, source);
        }
        let ours = NmlDocument {
            tracks: vec![NmlTrack { title: "Renamed".to_owned(), comment: "one\ntwo".to_owned(), ..eight() }],
            playlists: Vec::new(),
        };
        let (text, _) = merge(&crlf, &ours, &stamp()).unwrap();
        assert!(!text.replace("\r\n", "").contains('\n'), "every line ends in CRLF");
        assert!(text.contains("COMMENT=\"one&#xA;two\""));
        assert_eq!(text.replace("\r\n", "\n"), merge(&lf, &ours, &stamp()).unwrap().0);
    }

    #[test]
    fn traktor_only_cues_and_markers_survive_a_merge() {
        let cue = |name: &str, kind, start_ms, len_ms, hotcue| NmlCue { name: name.to_owned(), kind, start_ms, len_ms, hotcue };
        let ours = NmlDocument {
            tracks: vec![NmlTrack {
                cues: vec![
                    // Slot C holds Traktor's fade-in marker; slot H Traktor's "VOC".
                    cue("Ours", CueKind::Cue, 2500.0, 0.0, Some(2)),
                    cue("", CueKind::Cue, 7100.0, 0.0, Some(7)),
                    // Copies of Traktor's memory cue and memory loop, within a millisecond.
                    cue("", CueKind::Cue, 8000.4, 0.0, None),
                    cue("", CueKind::Loop, 9000.0, 1000.0, None),
                ],
                ..eight()
            }],
            playlists: Vec::new(),
        };
        let (text, _, doc) = merged(&ours);
        let cues = &doc.tracks[0].cues;
        let kinds: Vec<(Option<u8>, CueKind)> = cues.iter().map(|cue| (cue.hotcue, cue.kind)).collect();
        assert_eq!(
            kinds,
            [
                (Some(0), CueKind::Cue),
                (Some(1), CueKind::Cue),
                (Some(2), CueKind::Cue),
                (Some(3), CueKind::FadeOut),
                (Some(4), CueKind::Load),
                (Some(5), CueKind::Loop),
                (Some(6), CueKind::Cue),
                (Some(7), CueKind::Cue),
                (None, CueKind::FadeIn),
                (None, CueKind::Cue),
                (None, CueKind::Loop),
            ]
        );
        let starts = [31.415_926, 1000.0, 2500.0, 3000.0, 4000.0, 5000.0, 6000.0, 7100.0, 2000.0, 8000.4, 9000.0];
        for (cue, start) in cues.iter().zip(starts) {
            assert!((cue.start_ms - start).abs() < 1e-6, "{} != {start}", cue.start_ms);
        }
        assert!((cues[10].len_ms - 1000.0).abs() < 1e-6, "our loop replaces Traktor's copy");
        // Traktor's own cue in a free slot keeps every attribute, its colour among them.
        assert!(text.contains(
            "<CUE_V2 NAME=\"AutoGrid\" DISPL_ORDER=\"0\" TYPE=\"0\" START=\"31.415926\" LEN=\"0.000000\" REPEATS=\"-1\" HOTCUE=\"0\" COLOR=\"#FFFFFF\">"
        ));
        assert!(text.contains("TYPE=\"1\" START=\"2000.000000\" LEN=\"0.000000\" REPEATS=\"-1\" HOTCUE=\"-1\""));
        assert!(!text.contains("NAME=\"VOC\""));
        assert_eq!(merge(&text, &ours, &stamp()).unwrap().0, text, "a second merge changes nothing");
    }

    #[test]
    fn merging_appends_new_entries_and_recounts_the_collection() {
        let fresh = NmlTrack { title: "Fresh".to_owned(), ..track("/:Music/:New/:", "fresh.mp3") };
        let other = NmlTrack { title: "Other".to_owned(), ..track("/:Music/:New/:", "other.mp3") };
        let ours = NmlDocument { tracks: vec![fresh.clone(), other, fresh], playlists: Vec::new() };
        let (text, report, doc) = merged(&ours);
        assert_eq!(report, MergeReport { tracks_added: 2, ..MergeReport::default() });
        assert!(text.contains("<COLLECTION ENTRIES=\"4\">"));
        let titles: Vec<&str> = doc.tracks.iter().map(|entry| entry.title.as_str()).collect();
        assert_eq!(titles, ["Eight Cues", "Crazy", "Fresh", "Other"]);
    }

    #[test]
    fn a_new_entry_takes_the_volume_id_traktor_already_uses() {
        let known_volume = track("/:New/:", "a.mp3");
        let other_volume = NmlTrack {
            location: NmlLocation { volume: "E:".to_owned(), ..known_volume.location.clone() },
            ..NmlTrack::default()
        };
        let ours = NmlDocument { tracks: vec![known_volume, other_volume], playlists: Vec::new() };
        let (text, _, doc) = merged(&ours);
        assert!(text.contains("<LOCATION DIR=\"/:New/:\" FILE=\"a.mp3\" VOLUME=\"D:\" VOLUMEID=\"1a2b3c4d\"></LOCATION>\n"));
        assert!(text.contains("<LOCATION DIR=\"/:New/:\" FILE=\"a.mp3\" VOLUME=\"E:\"></LOCATION>\n"));
        assert_eq!(doc.tracks[3].location.volume_id, "");
    }

    #[test]
    fn a_same_named_playlist_takes_rbxport_order_and_keeps_its_own_extra_tracks() {
        // Our copy of the first track names its folders in another case: the
        // playlist still names the entry the way the collection does.
        let ours_eight = track("/:music/:dj/:", "eight.mp3");
        let fresh = track("/:New/:", "fresh.mp3");
        let fresh_key = fresh.location.primary_key();
        let ours = NmlDocument {
            tracks: vec![ours_eight.clone(), fresh],
            playlists: vec![
                NmlNode::Folder {
                    name: "Sets".to_owned(),
                    children: vec![NmlNode::Playlist {
                        name: "Warm up".to_owned(),
                        uuid: "ours".to_owned(),
                        keys: vec![fresh_key.clone(), ours_eight.location.primary_key(), fresh_key.clone()],
                    }],
                },
                NmlNode::Playlist { name: "Smart".to_owned(), uuid: "u1".to_owned(), keys: vec![fresh_key.clone()] },
                NmlNode::Folder {
                    name: "Crate".to_owned(),
                    children: vec![NmlNode::Playlist { name: "Digging".to_owned(), uuid: "u2".to_owned(), keys: Vec::new() }],
                },
            ],
        };
        let (text, report, doc) = merged(&ours);
        assert_eq!(
            report,
            MergeReport { tracks_added: 1, tracks_updated: 1, playlists_added: 2, playlists_updated: 1, folders_added: 1 }
        );
        let warm_up = NmlNode::Playlist {
            name: "Warm up".to_owned(),
            uuid: "fedcba9876543210fedcba9876543210".to_owned(),
            keys: vec![fresh_key.clone(), EIGHT.to_owned(), CRAZY.to_owned()],
        };
        assert_eq!(doc.playlists.get(1), Some(&NmlNode::Folder { name: "Sets".to_owned(), children: vec![warm_up] }));
        let names: Vec<&str> = doc
            .playlists
            .iter()
            .map(|node| match node {
                NmlNode::Folder { name, .. } | NmlNode::Playlist { name, .. } | NmlNode::SmartList { name } => name.as_str(),
            })
            .collect();
        // A smart list is never taken for a playlist of the same name.
        assert_eq!(names, ["_LOOPS", "Sets", "Smart", "Empty", "Smart", "Crate"]);
        assert!(text.contains("<SUBNODES COUNT=\"6\">"));
        assert!(text.contains("<PLAYLIST ENTRIES=\"3\" TYPE=\"LIST\" UUID=\"fedcba9876543210fedcba9876543210\">"));
    }

    #[test]
    fn merging_twice_with_one_stamp_gives_the_same_bytes() {
        let ours = NmlDocument {
            tracks: vec![
                NmlTrack {
                    title: "Eight".to_owned(),
                    bpm: Some(124.0),
                    lock: true,
                    grid: vec![GridMarker { start_ms: 57.0, bpm: 124.0 }],
                    cues: vec![NmlCue { name: String::new(), kind: CueKind::Loop, start_ms: 1000.0, len_ms: 2000.0, hotcue: None }],
                    play_count: 9,
                    release_year: 2016,
                    ..eight()
                },
                NmlTrack { title: "Fresh".to_owned(), ..track("/:New/:", "fresh.mp3") },
            ],
            playlists: vec![
                NmlNode::Folder {
                    name: "Sets".to_owned(),
                    children: vec![NmlNode::Playlist { name: "Warm up".to_owned(), uuid: "x".to_owned(), keys: vec![EIGHT.to_owned()] }],
                },
                NmlNode::Playlist { name: "New".to_owned(), uuid: "y".to_owned(), keys: vec!["D:/:New/:fresh.mp3".to_owned()] },
            ],
        };
        let (once, first) = merge(FIXTURE, &ours, &stamp()).unwrap();
        assert_eq!(merge(FIXTURE, &ours, &stamp()).unwrap().0, once);
        let (twice, second) = merge(&once, &ours, &stamp()).unwrap();
        assert_eq!(twice, once);
        assert_eq!((first.tracks_added, first.playlists_added), (1, 1));
        assert_eq!(second, MergeReport { tracks_updated: 2, ..MergeReport::default() });
    }

    #[test]
    fn a_document_that_is_not_nml_is_refused() {
        let ours = NmlDocument::default();
        for text in ["", "not xml", "<DJ_PLAYLISTS><COLLECTION></COLLECTION></DJ_PLAYLISTS>", "<NML VERSION=\"19\"></NML>"] {
            assert_eq!(merge(text, &ours, &stamp()), Err(MergeError::NotACollection), "{text}");
        }
        assert_eq!(MergeError::NotACollection.to_string(), "that file is not a Traktor collection");
    }

    #[test]
    fn a_collection_cut_short_or_missing_entries_is_refused() {
        let ours = NmlDocument { tracks: vec![eight()], playlists: Vec::new() };
        let whole = canonical_fixture();
        let second = whole.find("<ENTRY MODIFIED_DATE=\"2026/12/13\" MODIFIED_TIME=\"5000\"").unwrap();
        let end = whole.find("</COLLECTION>").unwrap();
        // Cut off in the middle of the collection.
        assert_eq!(merge(&whole[..second], &ours, &stamp()), Err(MergeError::Incomplete));
        // Closed properly, but one entry short of the two it declares.
        let short = format!("{}{}", &whole[..second], &whole[end..]);
        assert_eq!(merge(&short, &ours, &stamp()), Err(MergeError::Incomplete));
        // Recounted, the same file merges.
        let recounted = short.replace("<COLLECTION ENTRIES=\"2\">", "<COLLECTION ENTRIES=\"1\">");
        assert!(merge(&recounted, &ours, &stamp()).is_ok());
    }
}
