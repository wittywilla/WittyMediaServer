// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Playlist files in a music library: M3U, M3U8, PLS, XSPF, ASX, WAX, WVX and WPL become lists of the songs they name
//! that are in the library. A playlist is a list of names, so a web address, or a path leading out of the library,
//! simply finds nothing: a playlist can't make the server fetch or read anything.

use std::path::{Path, PathBuf};

use super::tags::clean_path;
use crate::subtitles::text::decode_text;
use crate::subtitles::xml::{Token, tokenize};

/// The biggest playlist file read.
pub const MAX_PLAYLIST_FILE: usize = 16 << 20;
/// The most entries one playlist gives.
pub const MAX_PLAYLIST_ENTRIES: usize = 100_000;
const MAX_XML_TOKENS: usize = 2 << 20;

/// The format id a playlist file's name says: m3u (also m3u8), pls, xspf, asx (also wax, wvx, wpl).
pub fn playlist_format(name: &str) -> Option<&'static str> {
    let ext = name.rfind('.').map(|i| name[i + 1..].to_ascii_lowercase())?;
    Some(match ext.as_str() {
        "m3u" | "m3u8" => "m3u",
        "pls" => "pls",
        "xspf" => "xspf",
        "asx" | "wax" | "wvx" | "wpl" => "asx",
        _ => return None,
    })
}

/// Reads the entries of a playlist file, in order, as written. `format` is an id from [`playlist_format`] or an
/// extension ("m3u8", "wpl"...). An unknown format gives nothing.
pub fn parse_entries(format: &str, bytes: &[u8]) -> Vec<String> {
    if bytes.len() > MAX_PLAYLIST_FILE {
        return Vec::new();
    }
    let text = decode_text(bytes);
    let format = playlist_format(&format!("x.{format}")).unwrap_or("");
    match format {
        "m3u" => parse_m3u(&text),
        "pls" => parse_pls(&text),
        "xspf" => parse_xspf(&text),
        "asx" => parse_asx(&text),
        _ => Vec::new(),
    }
}

fn parse_m3u(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim().trim_start_matches('\u{FEFF}').trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .take(MAX_PLAYLIST_ENTRIES)
        .map(str::to_owned)
        .collect()
}

fn parse_pls(text: &str) -> Vec<String> {
    let mut entries: Vec<(u32, String)> = Vec::new();
    for line in text.lines() {
        let Some((k, v)) = line.trim().split_once('=') else { continue };
        if k.len() < 5 || !k.is_char_boundary(4) || !k[..4].eq_ignore_ascii_case("file") {
            continue;
        }
        if let Ok(n) = k[4..].parse::<u32>()
            && n > 0
            && entries.len() < MAX_PLAYLIST_ENTRIES
        {
            entries.push((n, v.trim().to_owned()));
        }
    }
    entries.sort_by_key(|(n, _)| *n); // numbered, usually in order
    entries.into_iter().map(|(_, f)| f).collect()
}

fn parse_xspf(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    let mut current = String::new();
    for tok in tokenize(text, MAX_XML_TOKENS) {
        match tok {
            Token::Start { name, .. } => {
                inside = name == "location";
                current.clear();
            }
            Token::Text(t) if inside => current.push_str(&t),
            Token::End { .. } => {
                if inside && !current.trim().is_empty() {
                    out.push(current.trim().to_owned());
                }
                inside = false;
            }
            Token::Text(_) => {}
        }
        if out.len() >= MAX_PLAYLIST_ENTRIES {
            break;
        }
    }
    out
}

/// ASX and WPL: an element (`ref`, `media`) with the reference in an attribute (`href`, `src`).
fn parse_asx(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for tok in tokenize(text, MAX_XML_TOKENS) {
        if let Token::Start { name, attrs } = tok
            && matches!(name.to_lowercase().as_str(), "ref" | "media")
        {
            for (k, v) in attrs {
                if matches!(k.to_lowercase().as_str(), "href" | "src") {
                    out.push(v.trim().to_owned());
                }
            }
        }
        if out.len() >= MAX_PLAYLIST_ENTRIES {
            break;
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(h) = s.get(i + 1..i + 3)
            && let Ok(v) = u8::from_str_radix(h, 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Resolves an entry to a path: relative to the playlist's folder, or given in full ("file:" addresses and Windows
/// style backslashes included). A web address (anything with "://" other than `file://`) has no path here.
pub fn playlist_target(dir: &Path, entry: &str) -> Option<PathBuf> {
    let entry = entry.trim();
    let mut path = if entry.len() >= 7 && entry.is_char_boundary(7) && entry[..7].eq_ignore_ascii_case("file://") {
        let rest = &entry[7..];
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        let p = percent_decode(rest.split(['?', '#']).next().unwrap_or(""));
        // file:///C:/Music
        let b = p.as_bytes();
        if b.len() > 2 && b[0] == b'/' && b[2] == b':' { p[1..].to_owned() } else { p }
    } else if entry.contains("://") {
        return None;
    } else {
        entry.to_owned()
    };
    path = path.replace('\\', "/");
    if path.is_empty() {
        return None;
    }
    let p = Path::new(&path);
    let full = if p.is_absolute() { p.to_owned() } else { dir.join(p) };
    Some(clean_path(&full))
}

/// What a playlist file came to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvedPlaylist {
    /// The songs it names that `in_library` accepted, in order, without repeats.
    pub songs: Vec<PathBuf>,
    /// Every song is in the playlist file's own folder: this is the track list a rip or a download leaves beside an
    /// album ("00-artist-album.m3u"), which is not one of the owner's playlists.
    pub is_album_tracklist: bool,
}

/// Parses a playlist file and keeps the entries `in_library` says are songs of the library.
pub fn resolve_playlist(playlist_path: &Path, bytes: &[u8], in_library: impl Fn(&Path) -> bool) -> ResolvedPlaylist {
    let Some(format) = playlist_format(&playlist_path.to_string_lossy()) else { return ResolvedPlaylist::default() };
    let dir = playlist_path.parent().unwrap_or(Path::new(""));
    let mut songs: Vec<PathBuf> = Vec::new();
    let mut own_folder = true;
    for e in parse_entries(format, bytes) {
        let Some(p) = playlist_target(dir, &e) else { continue };
        if !songs.contains(&p) && in_library(&p) {
            own_folder = own_folder && p.parent() == Some(dir);
            songs.push(p);
        }
    }
    let is_album_tracklist = !songs.is_empty() && own_folder;
    ResolvedPlaylist { songs, is_album_tracklist }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_formats() {
        for (format, input) in [
            ("m3u", "#EXTM3U\n#EXTINF:100,Song\n01 One.mp3\n\nsub/Two.flac\nhttp://evil.test/x.mp3\n"),
            ("m3u8", "\u{FEFF}#EXTM3U\r\n01 One.mp3\r\nsub/Two.flac\r\nhttp://evil.test/x.mp3\r\n"),
            (
                "pls",
                "[playlist]\nNumberOfEntries=3\nFile2=sub/Two.flac\nFile1=01 One.mp3\nFile3=http://evil.test/x.mp3\nTitle1=a\n",
            ),
            (
                "xspf",
                r#"<?xml version="1.0"?><playlist xmlns="http://xspf.org/ns/0/"><trackList><track><location>01 One.mp3</location></track><track><title>x</title><location>sub/Two.flac</location></track><track><location>http://evil.test/x.mp3</location></track></trackList></playlist>"#,
            ),
            (
                "asx",
                r#"<asx version="3.0"><entry><ref href="01 One.mp3"/></entry><entry><ref href="sub/Two.flac"/></entry><entry><ref href="http://evil.test/x.mp3"/></entry></asx>"#,
            ),
            (
                "wax",
                r#"<ASX VERSION="3.0"><ENTRY><REF HREF="01 One.mp3"></ENTRY><ENTRY><REF HREF="sub/Two.flac"></ENTRY><ENTRY><REF HREF="http://evil.test/x.mp3"></ENTRY></ASX>"#,
            ),
            (
                "wvx",
                r#"<asx version="3.0"><entry><ref href="01 One.mp3"/></entry><entry><ref href="sub/Two.flac"/></entry><entry><ref href="http://evil.test/x.mp3"/></entry></asx>"#,
            ),
            (
                "wpl",
                r#"<?wpl version="1.0"?><smil><body><seq><media src="01 One.mp3"/><media src="sub/Two.flac"/><media src="http://evil.test/x.mp3"/></seq></body></smil>"#,
            ),
        ] {
            let got = parse_entries(format, input.as_bytes());
            assert!(got.len() == 3 && got[0] == "01 One.mp3" && got[1] == "sub/Two.flac", "{format}: {got:?}");
        }
        assert!(parse_entries("txt", b"a.mp3").is_empty());
    }

    #[test]
    fn playlist_targets() {
        let dir = Path::new("/music/album");
        assert_eq!(playlist_target(dir, "http://evil.test/x.mp3"), None);
        assert_eq!(playlist_target(dir, "rtsp://evil.test/x"), None);
        assert_eq!(playlist_target(dir, "a.mp3"), Some(PathBuf::from("/music/album/a.mp3")));
        assert_eq!(playlist_target(dir, r"sub\b.mp3"), Some(PathBuf::from("/music/album/sub/b.mp3")));
        assert_eq!(playlist_target(dir, "../other/c.mp3"), Some(PathBuf::from("/music/other/c.mp3")));
        assert_eq!(playlist_target(dir, "file:///music/x%20y.mp3"), Some(PathBuf::from("/music/x y.mp3")));
        assert_eq!(playlist_target(dir, "/abs/d.mp3"), Some(PathBuf::from("/abs/d.mp3")));
        assert_eq!(playlist_target(dir, ""), None);
    }

    #[test]
    fn only_songs_in_the_library_count() {
        let lib = |p: &Path| p.starts_with("/music");
        let r = resolve_playlist(
            Path::new("/music/lists/mix.m3u"),
            b"../a/1.mp3\n../a/1.mp3\n/etc/passwd\nhttp://x/y.mp3\n/music/b/2.mp3\n",
            lib,
        );
        assert_eq!(r.songs, vec![PathBuf::from("/music/a/1.mp3"), PathBuf::from("/music/b/2.mp3")]);
        assert!(!r.is_album_tracklist);
        let r = resolve_playlist(Path::new("/music/a/00-album.m3u"), b"1.mp3\n2.mp3\n", lib);
        assert!(r.is_album_tracklist);
    }

    /// Hostile files never panic or give more than the limit (the Go fuzz test's intent).
    #[test]
    fn hostile_files_are_safe() {
        let samples: Vec<Vec<u8>> = vec![
            b"#EXTM3U\n#EXTINF:1,a\n../a.mp3\n".to_vec(),
            b"[playlist]\nFile99999999999999999999=a".to_vec(),
            br#"<!DOCTYPE a [<!ENTITY x "xxxxxxxx"><!ENTITY y "&x;&x;&x;&x;">]><playlist>&y;</playlist>"#.to_vec(),
            b"\xff\xfe#\x00E\x00".to_vec(),
            b"<ref href=\"".to_vec(),
            "<ref href=\"a\"/>".repeat(200_000).into_bytes(),
            "a.mp3\n".repeat(300_000).into_bytes(),
            "File1=a\n".repeat(300_000).into_bytes(),
        ];
        for s in &samples {
            for f in ["m3u", "pls", "xspf", "asx"] {
                assert!(parse_entries(f, s).len() <= MAX_PLAYLIST_ENTRIES);
            }
        }
    }
}
