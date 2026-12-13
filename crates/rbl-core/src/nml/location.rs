//! Where a track is, the way Traktor names it.
//!
//! `LOCATION VOLUME="D:" DIR="/:Music/:DJ/:" FILE="x.mp3"
//! VOLUMEID="1a2b3c4d"`: on Windows the volume is the drive letter and its
//! id the volume serial; on macOS the volume is the disk's name (the startup
//! disk's for a path outside `/Volumes`). Every folder in `DIR` is followed
//! by `/:`. A track's `PRIMARYKEY` is `VOLUME + DIR + FILE` [OBS: a Traktor
//! Pro 4 `collection.nml`; DOC polamjag, vibedrive].
//!
//! The codec works on strings only: a name holding `"`, `<` or `&` round-trips,
//! and the XML escaping happens when the element is written.

use std::path::PathBuf;

use unicode_normalization::UnicodeNormalization as _;

/// What `DIR` puts after every folder, and before the first.
const SEPARATOR: &str = "/:";

/// A track's place as Traktor writes it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NmlLocation {
    pub volume: String,
    pub volume_id: String,
    pub dir: String,
    pub file: String,
}

/// Which way a local path names its disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathStyle<'a> {
    /// `D:\Music\x.mp3`: the drive letter is the volume.
    Windows,
    /// `/Volumes/USB/x.mp3` or `/Users/me/x.mp3`, the latter on the disk named `startup_volume`.
    Mac { startup_volume: &'a str },
}

impl PathStyle<'_> {
    /// The style of the system this runs on.
    pub fn native(startup_volume: &str) -> PathStyle<'_> {
        if cfg!(windows) {
            PathStyle::Windows
        } else {
            PathStyle::Mac { startup_volume }
        }
    }
}

impl NmlLocation {
    /// `VOLUME + DIR + FILE`, the key a playlist names the track by.
    pub fn primary_key(&self) -> String {
        let mut key = String::with_capacity(self.volume.len() + self.dir.len() + self.file.len());
        key.push_str(&self.volume);
        key.push_str(&self.dir);
        key.push_str(&self.file);
        key
    }
}

/// The location of a local path. `None` for an empty, relative or UNC path,
/// or one without a file name. `volume_id` is left empty; callers fill it.
pub fn location_of(path: &str, style: PathStyle<'_>) -> Option<NmlLocation> {
    let (volume, rest) = match style {
        PathStyle::Windows => {
            let mut chars = path.chars();
            let letter = chars.next().filter(char::is_ascii_alphabetic)?;
            let rest = chars.as_str().strip_prefix(':')?;
            if !rest.starts_with(['\\', '/']) {
                return None;
            }
            (format!("{}:", letter.to_ascii_uppercase()), rest)
        }
        PathStyle::Mac { startup_volume } => {
            if !path.starts_with('/') || path.starts_with("//") {
                return None;
            }
            if let Some(below) = path.strip_prefix("/Volumes/") {
                let (name, rest) = below.split_once('/')?;
                if name.is_empty() {
                    return None;
                }
                (name.to_owned(), rest)
            } else {
                (startup_volume.to_owned(), path)
            }
        }
    };
    if volume.is_empty() {
        return None;
    }
    let separators: &[char] = if matches!(style, PathStyle::Windows) { &['\\', '/'] } else { &['/'] };
    let mut segments: Vec<&str> = rest.split(separators).filter(|segment| !segment.is_empty()).collect();
    let file = segments.pop()?.to_owned();
    let mut dir = String::from(SEPARATOR);
    for segment in segments {
        dir.push_str(segment);
        dir.push_str(SEPARATOR);
    }
    Some(NmlLocation { volume, volume_id: String::new(), dir, file })
}

/// The local path a location names; `None` when it cannot be one.
pub fn path_of(location: &NmlLocation, style: PathStyle<'_>) -> Option<PathBuf> {
    if location.file.is_empty() || location.volume.is_empty() {
        return None;
    }
    let segments = location.dir.split(SEPARATOR).filter(|segment| !segment.is_empty());
    let mut path = String::with_capacity(location.volume.len() + location.dir.len() + location.file.len() + 10);
    match style {
        PathStyle::Windows => {
            if !is_drive(&location.volume) {
                return None;
            }
            path.push_str(&location.volume);
            path.push('\\');
            for segment in segments {
                path.push_str(segment);
                path.push('\\');
            }
        }
        PathStyle::Mac { startup_volume } => {
            if location.volume == startup_volume {
                path.push('/');
            } else {
                path.push_str("/Volumes/");
                path.push_str(&location.volume);
                path.push('/');
            }
            for segment in segments {
                path.push_str(segment);
                path.push('/');
            }
        }
    }
    path.push_str(&location.file);
    Some(PathBuf::from(path))
}

/// A primary key in the form two keys are compared in: NFC, and lowercase
/// when the volume is a drive letter, since Windows names are not case
/// sensitive.
pub fn normalized_key(key: &str) -> String {
    let composed: String = key.nfc().collect();
    if composed.get(..2).is_some_and(is_drive) {
        composed.to_lowercase()
    } else {
        composed
    }
}

/// `D:` and the like: one ASCII letter and a colon.
fn is_drive(volume: &str) -> bool {
    let bytes = volume.as_bytes();
    bytes.len() == 2 && bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.get(1) == Some(&b':')
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const MAC: PathStyle<'static> = PathStyle::Mac { startup_volume: "Macintosh HD" };

    fn location(volume: &str, dir: &str, file: &str) -> NmlLocation {
        NmlLocation { volume: volume.to_owned(), volume_id: String::new(), dir: dir.to_owned(), file: file.to_owned() }
    }

    #[test]
    fn a_windows_path_becomes_a_drive_volume_and_colon_separated_dir() {
        let name = "Beyoncé & Jay-Z — \"Crazy\" <Live>.mp3";
        let expected = location("D:", "/:Music/:DJ/:Music/:", name);
        let backslashed = format!("D:\\Music\\DJ\\Music\\{name}");
        assert_eq!(location_of(&backslashed, PathStyle::Windows), Some(expected.clone()));
        let slashed = format!("D:/Music/DJ/Music/{name}");
        assert_eq!(location_of(&slashed, PathStyle::Windows), Some(expected.clone()));
        assert_eq!(path_of(&expected, PathStyle::Windows), Some(PathBuf::from(backslashed)));
        assert_eq!(expected.primary_key(), format!("D:/:Music/:DJ/:Music/:{name}"));
        assert_eq!(location_of("D:\\x.mp3", PathStyle::Windows), Some(location("D:", "/:", "x.mp3")));
        assert_eq!(location_of("d:\\x.mp3", PathStyle::Windows), Some(location("D:", "/:", "x.mp3")));
        assert_eq!(path_of(&location("D:", "/:", "x.mp3"), PathStyle::Windows), Some(PathBuf::from("D:\\x.mp3")));
    }

    #[test]
    fn a_location_with_special_characters_round_trips_through_the_document() {
        let name = "Beyoncé & Jay-Z — \"Crazy\" <Live>.mp3";
        let mut found = location_of(&format!("D:\\Music\\{name}"), PathStyle::Windows).unwrap();
        found.volume_id = "1a2b3c4d".to_owned();
        let mut element = crate::nml::tree::Element::new("LOCATION");
        element.set_attr("DIR", &found.dir);
        element.set_attr("FILE", &found.file);
        element.set_attr("VOLUME", &found.volume);
        element.set_attr("VOLUMEID", &found.volume_id);
        let mut text = String::new();
        element.write(&mut text);
        assert_eq!(
            text,
            "<LOCATION DIR=\"/:Music/:\" FILE=\"Beyoncé &amp; Jay-Z — &quot;Crazy&quot; &lt;Live>.mp3\" \
             VOLUME=\"D:\" VOLUMEID=\"1a2b3c4d\"></LOCATION>\n"
        );
        let back = crate::nml::tree::parse(&text).unwrap();
        assert_eq!(back.attr("FILE"), Some(name));
        assert_eq!(back.attr("DIR"), Some("/:Music/:"));
    }

    #[test]
    fn a_mac_path_on_the_startup_disk_uses_the_startup_volume_name() {
        let found = location_of("/Users/me/Music/a.mp3", MAC).unwrap();
        assert_eq!(found, location("Macintosh HD", "/:Users/:me/:Music/:", "a.mp3"));
        assert_eq!(path_of(&found, MAC), Some(PathBuf::from("/Users/me/Music/a.mp3")));
    }

    #[test]
    fn a_mac_path_under_volumes_uses_that_volume() {
        let found = location_of("/Volumes/USB A/Music/a.mp3", MAC).unwrap();
        assert_eq!(found, location("USB A", "/:Music/:", "a.mp3"));
        assert_eq!(path_of(&found, MAC), Some(PathBuf::from("/Volumes/USB A/Music/a.mp3")));
        // A Windows collection read on a Mac names paths that are not there.
        assert_eq!(path_of(&location("D:", "/:Music/:", "a.mp3"), MAC), Some(PathBuf::from("/Volumes/D:/Music/a.mp3")));
    }

    #[test]
    fn a_unc_or_relative_path_has_no_location() {
        for path in ["\\\\nas\\share\\x.mp3", "//nas/share/x.mp3", "x.mp3", "", "D:", "D:\\", "D:x.mp3", "1:\\x.mp3"] {
            assert_eq!(location_of(path, PathStyle::Windows), None, "{path}");
        }
        for path in ["x.mp3", "", "//nas/x.mp3", "/Volumes/", "/Volumes//a.mp3", "/", "D:\\x.mp3"] {
            assert_eq!(location_of(path, MAC), None, "{path}");
        }
        assert_eq!(path_of(&location("Macintosh HD", "/:a/:", "x.mp3"), PathStyle::Windows), None);
        assert_eq!(path_of(&location("D:", "/:a/:", ""), PathStyle::Windows), None);
    }

    #[test]
    fn primary_keys_match_across_case_and_unicode_form_on_a_drive_letter() {
        let composed = "D:/:Music/:Beyonc\u{e9}.mp3";
        let decomposed = "d:/:MUSIC/:Beyonce\u{301}.MP3";
        assert_eq!(normalized_key(composed), normalized_key(decomposed));
        // A Mac volume name is kept as written: its disks may be case sensitive.
        assert_ne!(normalized_key("USB/:a.mp3"), normalized_key("usb/:a.mp3"));
        assert_eq!(normalized_key("USB/:Beyonc\u{e9}.mp3"), normalized_key("USB/:Beyonce\u{301}.mp3"));
    }
}
