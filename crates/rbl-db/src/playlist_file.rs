//! The playlist files other music apps write: M3U, M3U8 and PLS.
//!
//! Only the list itself is read, the files in their order. Titles and lengths
//! in the file are ignored: a track's tags say those better.

use std::path::{Path, PathBuf};

/// What a playlist file lists.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PlaylistFile {
    /// The files in the list's order. A relative path in the list is joined
    /// to the folder the playlist file is in.
    pub files: Vec<PathBuf>,
    /// Entries that name no file on this computer, such as a radio stream.
    pub remote: Vec<String>,
}

fn has_extension(path: &Path, wanted: &str) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case(wanted))
}

/// Whether `path` is named like a playlist file [`read`] understands.
pub fn is_playlist_file(path: &Path) -> bool {
    ["m3u", "m3u8", "pls"].iter().any(|extension| has_extension(path, extension))
}

/// Reads the playlist file at `path`.
pub fn read(path: &Path) -> std::io::Result<PlaylistFile> {
    let text = decoded(&std::fs::read(path)?);
    let dir = path.parent().unwrap_or_else(|| Path::new(""));
    let mut list = PlaylistFile::default();
    let lines = text.split(['\r', '\n']);
    if has_extension(path, "pls") {
        let mut entries: Vec<(u32, &str)> = lines.filter_map(pls_entry).collect();
        entries.sort_by_key(|(number, _)| *number);
        for (_, entry) in entries {
            list.add(entry, dir);
        }
    } else {
        for line in lines.filter(|line| !line.starts_with('#')) {
            list.add(line, dir);
        }
    }
    Ok(list)
}

/// The number and the path of a PLS file's `File1=...` line.
fn pls_entry(line: &str) -> Option<(u32, &str)> {
    let (key, entry) = line.split_once('=')?;
    let number = key.trim().to_ascii_lowercase().strip_prefix("file")?.parse().ok()?;
    Some((number, entry))
}

impl PlaylistFile {
    fn add(&mut self, entry: &str, dir: &Path) {
        let entry = entry.trim();
        if entry.is_empty() {
            return;
        }
        if let Some(file) = crate::xml::file_path(entry) {
            self.files.push(file);
        } else if entry.contains("://") {
            self.remote.push(entry.to_owned());
        } else {
            self.files.push(dir.join(entry));
        }
    }
}

/// Windows-1252's bytes 0x80 to 0x9F, the only ones that are not the
/// character of the same number. The five it leaves undefined are kept.
const WINDOWS_1252_HIGH: [char; 32] = [
    '\u{20ac}', '\u{81}', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2c6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8d}', '\u{17d}', '\u{8f}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2dc}', '\u{2122}', '\u{161}', '\u{203a}', '\u{153}', '\u{9d}', '\u{17e}', '\u{178}',
];

/// UTF-8 when the bytes are that, with or without a byte order mark, and
/// otherwise the Windows-1252 older apps write.
fn decoded(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    std::str::from_utf8(bytes).map_or_else(
        |_| {
            bytes
                .iter()
                .map(|&byte| {
                    let high = byte.checked_sub(0x80).and_then(|at| WINDOWS_1252_HIGH.get(usize::from(at)));
                    high.copied().unwrap_or(char::from(byte))
                })
                .collect()
        },
        ToOwned::to_owned,
    )
}

/// The bytes of a `.m3u`, which apps read as Windows-1252. A list with a
/// character that has no place there is written as UTF-8 instead, since
/// another letter in a path would name another file.
pub fn m3u_bytes(text: &str) -> Vec<u8> {
    let byte = |c: char| {
        WINDOWS_1252_HIGH
            .iter()
            .zip(0x80_u8..)
            .find_map(|(&high, byte)| (high == c).then_some(byte))
            .or_else(|| u8::try_from(c).ok())
    };
    text.chars().map(byte).collect::<Option<Vec<u8>>>().unwrap_or_else(|| text.as_bytes().to_vec())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn read_as(name: &str, bytes: &[u8]) -> (PathBuf, PlaylistFile) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        (dir.path().to_path_buf(), read(&path).unwrap())
    }

    #[test]
    fn an_m3u_lists_its_files_in_order_without_the_comments_and_streams() {
        let text = "\u{feff}#EXTM3U\r\n#EXTINF:215,Artist - One\r\none.mp3\r\n\r\nsub/two.flac\r\n\
                    https://radio.example/stream\r\nfile:///C:/Music/three%20%26%20more.wav\r\n";
        let (dir, list) = read_as("set.M3U8", text.as_bytes());
        assert_eq!(list.files, [dir.join("one.mp3"), dir.join("sub/two.flac"), "C:/Music/three & more.wav".into()]);
        assert_eq!(list.remote, ["https://radio.example/stream"]);
    }

    #[test]
    fn a_pls_lists_its_files_by_number() {
        let text = "[playlist]\nFile10=ten.mp3\nTitle10=Ten\nfile2=two=2.mp3\nFile1=one.mp3\nLength1=-1\n\
                    NumberOfEntries=3\nVersion=2\n";
        let (dir, list) = read_as("set.pls", text.as_bytes());
        let files = vec![dir.join("one.mp3"), dir.join("two=2.mp3"), dir.join("ten.mp3")];
        assert_eq!(list, PlaylistFile { files, remote: Vec::new() });
    }

    #[test]
    fn an_older_apps_windows_1252_is_read_and_written() {
        let (dir, list) = read_as("old.m3u", b"Caf\xe9 \x96 \x80.mp3\n");
        assert_eq!(list.files, [dir.join("Caf\u{e9} \u{2013} \u{20ac}.mp3")]);
        assert_eq!(m3u_bytes("Caf\u{e9} \u{2013} \u{20ac}.mp3"), b"Caf\xe9 \x96 \x80.mp3");
        assert_eq!(m3u_bytes("\u{6771}\u{e9}.mp3"), "\u{6771}\u{e9}.mp3".as_bytes());
    }

    #[test]
    fn only_the_three_playlist_names_count() {
        for (name, wanted) in [("a.m3u", true), ("a.M3U8", true), ("a.pls", true), ("a.mp3", false), ("m3u", false)] {
            assert_eq!(is_playlist_file(Path::new(name)), wanted, "{name}");
        }
    }
}
