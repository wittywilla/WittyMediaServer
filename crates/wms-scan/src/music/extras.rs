// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What goes with a song or a title but is not one: a song's stems (the voice alone, the music without it, for
//! karaoke) and a short looping canvas video. Both are sound and video files, so a walk finds them like any other;
//! these say, by name alone, which title each would go with, so a scan can leave them out of the list (LIB-104,
//! LIB-105) only when that title is really there, and a song that merely has a dot in its name stays a song.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::subtitles::{DirFs, ext_of};

/// The largest file beside the media taken for a canvas: it loops on every device that opens it, a phone on mobile
/// data included, so a whole film someone named canvas.mp4 is not taken for one.
pub const MAX_CANVAS_SIDECAR: u64 = 64 << 20;
/// The longest canvas, in seconds.
pub const MAX_CANVAS_SECONDS: u32 = 60;
/// The largest canvas taken as an upload.
pub const MAX_CANVAS_UPLOAD: u64 = 30 << 20;
/// An empty file, in an item's folder of uploads, that says its canvas was cut from the video by the server.
pub const GENERATED_MARK: &str = ".canvas-generated";
/// The kinds of file a canvas can be, most wanted first.
pub const CANVAS_EXTS: [&str; 2] = [".mp4", ".webm"];
/// The part names a stem can have, in listing order.
pub const STEM_NAMES: [&str; 5] = ["vocals", "instrumental", "drums", "bass", "other"];
/// The name a Native Instruments `.stem.mp4` is listed under: one file holding every part as its own audio track.
pub const MULTITRACK: &str = "multitrack";
/// The kinds of file a stem can be.
pub const STEM_EXTS: [&str; 8] = [".flac", ".wav", ".m4a", ".mp3", ".ogg", ".opus", ".aac", ".webm"];

/// The part a name stands for ("accompaniment" is "instrumental"), or None.
pub fn stem_name(s: &str) -> Option<&'static str> {
    let s = s.trim().to_lowercase();
    Some(match s.as_str() {
        "multitrack" => MULTITRACK,
        "vocals" | "vocal" | "voice" | "acapella" | "a_cappella" | "acappella" => "vocals",
        "instrumental" | "accompaniment" | "karaoke" | "no_vocals" | "novocals" | "no-vocals" | "inst"
        | "minus_vocals" => "instrumental",
        "drums" | "drum" => "drums",
        "bass" => "bass",
        "other" => "other",
        _ => return None,
    })
}

fn stem_ext(name: &str) -> bool {
    let e = format!(".{}", ext_of(name).to_ascii_lowercase());
    STEM_EXTS.contains(&e.as_str())
}

/// A stem's type by its name only.
pub fn stem_mime(p: &str) -> &'static str {
    let l = p.to_lowercase();
    if l.ends_with(".stem.mp4") {
        return "audio/mp4";
    }
    match ext_of(&l) {
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "m4a" | "mp4" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "aac" => "audio/aac",
        "webm" => "audio/webm",
        _ => "application/octet-stream",
    }
}

/// A canvas's type by its name only.
pub fn canvas_mime(p: &str) -> &'static str {
    if ext_of(p).eq_ignore_ascii_case("webm") { "video/webm" } else { "video/mp4" }
}

/// Says from its first bytes whether a file is an MP4 (".mp4") or a WebM (".webm") video, whatever its name says.
pub fn video_ext(head: &[u8]) -> Option<&'static str> {
    if head.len() >= 12 && &head[4..8] == b"ftyp" {
        Some(".mp4")
    } else if head.len() >= 4 && head[..4] == [0x1A, 0x45, 0xDF, 0xA3] && head.windows(4).any(|w| w == b"webm") {
        Some(".webm")
    } else {
        None
    }
}

/// Says from its first bytes what kind of audio file this is, whatever its name says: ".flac", ".wav", ".ogg",
/// ".m4a", ".aac", ".mp3" or ".webm".
pub fn audio_ext(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"fLaC") {
        Some(".flac")
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WAVE" {
        Some(".wav")
    } else if b.starts_with(b"OggS") {
        Some(".ogg")
    } else if b.len() >= 12 && &b[4..8] == b"ftyp" {
        Some(".m4a")
    } else if b.len() >= 4 && b[..4] == [0x1A, 0x45, 0xDF, 0xA3] && b.windows(4).any(|w| w == b"webm") {
        Some(".webm")
    } else if b.starts_with(b"ID3") {
        Some(".mp3")
    } else if b.len() >= 2 && b[0] == 0xFF && b[1] & 0xF6 == 0xF0 {
        Some(".aac") // ADTS: layer bits are 00
    } else if b.len() >= 2 && b[0] == 0xFF && b[1] & 0xE0 == 0xE0 && b[1] & 0x06 != 0 {
        Some(".mp3") // an MPEG audio frame
    } else {
        None
    }
}

/// The title a file could go with: the folder the title's file is in, and its name without the extension in lower
/// case. `base` is empty for a canvas that goes with everything in the folder and the folders inside it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Owner {
    /// The title's folder.
    pub dir: PathBuf,
    /// The title's file name without extension, lower case; empty for a folder's canvas.
    pub base: String,
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn stem_of(name: &str) -> &str {
    name.rfind('.').map_or(name, |i| &name[..i])
}

/// The songs a path would be a stem of, if they exist. For "Song.flac": `Song.vocals.flac` and `Song.stem.mp4` beside
/// it; `Song.stems/vocals.wav` in a folder named after it; `stems/Song/vocals.wav`, `stems/Song.vocals.wav` and
/// `stems/Song.stem.mp4` in the album's stems folder. A file can fit more than one, so each is given.
pub fn stem_owners(p: &Path) -> Vec<Owner> {
    let dir = p.parent().unwrap_or(Path::new("")).to_owned();
    let name = name_of(p);
    let lname = name.to_lowercase();
    let mut out = Vec::new();
    let mut base = String::new();
    if lname.ends_with(".stem.mp4") {
        base = name[..name.len() - ".stem.mp4".len()].to_owned();
    } else if stem_ext(&name) {
        let rest = stem_of(&name);
        if let Some(i) = rest.rfind('.')
            && i > 0
            && let Some(part) = stem_name(&rest[i + 1..])
            && part != MULTITRACK
        {
            base = rest[..i].to_owned();
        }
    }
    if !base.is_empty() {
        out.push(Owner { dir: dir.clone(), base: base.to_lowercase() });
        if name_of(&dir).eq_ignore_ascii_case("stems") {
            out.push(Owner { dir: dir.parent().unwrap_or(&dir).to_owned(), base: base.to_lowercase() });
        }
    }
    // A part by its own name, in the song's folder of stems.
    if stem_ext(&name)
        && let Some(part) = stem_name(stem_of(&name))
        && part != MULTITRACK
    {
        let folder = name_of(&dir);
        let lf = folder.to_lowercase();
        if lf.ends_with(".stems") && lf.len() > ".stems".len() {
            out.push(Owner {
                dir: dir.parent().unwrap_or(&dir).to_owned(),
                base: lf[..lf.len() - ".stems".len()].to_owned(),
            });
        }
        if let Some(up) = dir.parent()
            && name_of(up).eq_ignore_ascii_case("stems")
        {
            out.push(Owner { dir: up.parent().unwrap_or(up).to_owned(), base: lf });
        }
    }
    out
}

/// The title a path would be the canvas of: "Film.canvas.mp4" goes with "Film" beside it, and "canvas.mp4" with
/// everything in its folder and the folders inside it (an album's songs, a show's episodes), said with an empty
/// `base`. None for any other name, and for a file too big to be taken for a canvas: that one is a film someone
/// named "canvas", and stays a film.
pub fn canvas_owner(p: &Path, size: u64) -> Option<Owner> {
    if size > MAX_CANVAS_SIDECAR {
        return None;
    }
    let name = name_of(p);
    let ext = ext_of(&name).to_ascii_lowercase();
    if ext != "mp4" && ext != "webm" {
        return None;
    }
    let base = stem_of(&name).to_lowercase();
    let dir = p.parent().unwrap_or(Path::new("")).to_owned();
    if base == "canvas" {
        Some(Owner { dir, base: String::new() })
    } else if base.ends_with(".canvas") && base.len() > ".canvas".len() {
        Some(Owner { dir, base: base[..base.len() - ".canvas".len()].to_owned() })
    } else {
        None
    }
}

/// The files beside the media that can be its canvas, in the order they are looked for: the track's or the film's own,
/// then the folder's (an album's), then the show's. `media` is the item's file, or its folder for a disc folder
/// (`is_dir`). `show_dir` is None for anything that is not an episode. Nothing is opened.
///
/// ```text
/// Song.canvas.mp4   .canvas/Song.mp4   canvas.mp4   .canvas/canvas.mp4   <show>/canvas.mp4   <show>/.canvas/canvas.mp4
/// ```
pub fn canvas_candidates(media: &Path, is_dir: bool, show_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let (dir, base) = if is_dir {
        (media.to_owned(), String::new())
    } else {
        (
            media.parent().unwrap_or(Path::new("")).to_owned(),
            media.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        )
    };
    let mut add = |d: &Path, name: &str| {
        for ext in CANVAS_EXTS {
            out.push(d.join(format!("{name}{ext}")));
        }
    };
    if !base.is_empty() {
        add(&dir, &format!("{base}.canvas"));
        add(&dir.join(".canvas"), &base);
    }
    add(&dir, "canvas");
    add(&dir.join(".canvas"), "canvas");
    if let Some(show) = show_dir
        && super::tags::clean_path(show) != super::tags::clean_path(&dir)
    {
        add(show, "canvas");
        add(&show.join(".canvas"), "canvas");
    }
    out
}

/// How many entries of the metadata folder are looked at for canvases.
const MAX_FOLDER_ENTRIES: usize = 20_000;

/// The canvases someone put in the metadata folder by hand, by the item each is for: `<anything> [item-12]-canvas.mp4`,
/// in it, in a library's folder or in a show's folder inside that. Only ordinary files count.
pub fn canvases_in_folder(root: &Path) -> std::collections::HashMap<i64, PathBuf> {
    fn item_of(name: &str) -> Option<i64> {
        let low = name.to_ascii_lowercase();
        let stem = CANVAS_EXTS.iter().find_map(|ext| low.strip_suffix(ext))?.strip_suffix("]-canvas")?;
        stem[stem.rfind("[item-")? + 6..].parse().ok()
    }
    let mut found = std::collections::HashMap::new();
    let mut seen = 0;
    let mut folders = vec![(root.to_owned(), 0)];
    while let Some((dir, depth)) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            seen += 1;
            if seen > MAX_FOLDER_ENTRIES {
                return found;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            // What the entry is without following it: a link is neither a file nor a folder here.
            let Ok(kind) = e.file_type() else { continue };
            if name.starts_with('.') {
                continue;
            }
            if kind.is_dir() && depth < 2 {
                folders.push((e.path(), depth + 1));
            } else if kind.is_file()
                && let Some(id) = item_of(&name)
            {
                found.entry(id).or_insert_with(|| e.path());
            }
        }
    }
    found
}

/// One part found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stem {
    /// The part: vocals, instrumental, drums, bass, other, or "multitrack".
    pub name: &'static str,
    /// Its file.
    pub path: PathBuf,
    /// Size in bytes.
    pub size: u64,
    /// Its type.
    pub mime: &'static str,
    /// Whether this is a Native Instruments file with every part in it.
    pub multitrack: bool,
    /// Whether it is in the server's own folder of uploads rather than beside the media.
    pub uploaded: bool,
}

/// Lists the stems of a song. `uploads` is the item's folder of uploads (checked first), then beside the song
/// "Song.flac": `Song.vocals.flac`, `Song.stems/vocals.wav`, `stems/Song/vocals.wav`, `stems/Song.vocals.wav` and
/// `Song.stem.mp4`. Demucs' two-stem output (no_vocals) counts as instrumental. Each part is listed once, from the
/// first place it is found. Only ordinary files count: links are left alone.
pub fn find_stems(fs: &dyn DirFs, media: &Path, uploads: Option<&Path>) -> Vec<Stem> {
    let mut found: Vec<Stem> = Vec::new();
    let mut add = |name: Option<&'static str>, dir: &Path, file: &crate::subtitles::DirEntryInfo, uploaded: bool| {
        let Some(name) = name else { return };
        if !file.is_file || found.iter().any(|s| s.name == name) {
            return;
        }
        found.push(Stem {
            name,
            path: dir.join(&file.name),
            size: file.size,
            mime: stem_mime(&file.name),
            multitrack: name == MULTITRACK,
            uploaded,
        });
    };
    if let Some(up) = uploads {
        let dir = up.join("stems");
        for e in fs.list(&dir) {
            if e.name.starts_with('.') {
                continue;
            }
            if e.name.eq_ignore_ascii_case("multitrack.stem.mp4") {
                add(Some(MULTITRACK), &dir, &e, true);
            } else if stem_ext(&e.name) {
                add(stem_name(stem_of(&e.name)), &dir, &e, true);
            }
        }
    }
    let dir = media.parent().unwrap_or(Path::new("")).to_owned();
    let base = media.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let lbase = base.to_lowercase();
    let by_name = |d: &Path, add: &mut dyn FnMut(Option<&'static str>, &Path, &crate::subtitles::DirEntryInfo)| {
        for e in fs.list(d) {
            let ln = e.name.to_lowercase();
            if !ln.starts_with(&format!("{lbase}.")) || e.is_dir {
                continue;
            }
            if ln == format!("{lbase}.stem.mp4") {
                add(Some(MULTITRACK), d, &e);
            } else if stem_ext(&e.name) {
                let part = stem_of(e.name.get(base.len() + 1..).unwrap_or("")).to_owned();
                add(stem_name(&part), d, &e);
            }
        }
    };
    let in_folder = |d: &Path, add: &mut dyn FnMut(Option<&'static str>, &Path, &crate::subtitles::DirEntryInfo)| {
        for e in fs.list(d) {
            if e.is_dir || e.name.starts_with('.') || !stem_ext(&e.name) {
                continue;
            }
            add(stem_name(stem_of(&e.name)), d, &e);
        }
    };
    let mut local = |n: Option<&'static str>, d: &Path, e: &crate::subtitles::DirEntryInfo| add(n, d, e, false);
    by_name(&dir, &mut local);
    in_folder(&dir.join(format!("{base}.stems")), &mut local);
    in_folder(&dir.join("stems").join(&base), &mut local);
    by_name(&dir.join("stems"), &mut local);
    let order = |n: &str| STEM_NAMES.iter().position(|s| *s == n).unwrap_or(STEM_NAMES.len());
    found.sort_by_key(|s| order(s.name));
    found
}

/// A file a scan found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Where it is.
    pub path: PathBuf,
    /// Whether it is sound or picture-and-sound.
    pub kind: FoundKind,
    /// Size in bytes.
    pub size: u64,
}

/// What a scan took a file for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundKind {
    /// A sound file.
    Audio,
    /// A video file.
    Video,
    /// Anything else (a playlist, a disc image...): never dropped.
    Other,
}

fn key_of(p: &Path) -> (PathBuf, String) {
    (
        p.parent().unwrap_or(Path::new("")).to_owned(),
        p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default(),
    )
}

/// Takes out of what a scan found the files that go with a title and are not titles themselves: a song's stems and a
/// canvas. One is left out only when the title it would go with was found too, so a real song with a dot in its name
/// ("Mr. Bass.flac") stays. What a scan no longer finds is removed from the library as usual, so ones listed before
/// this rule go at the next scan. Order is kept.
pub fn drop_title_extras(found: Vec<Found>) -> Vec<Found> {
    let mut titles: HashSet<(PathBuf, String)> = HashSet::new();
    let mut songs: HashSet<(PathBuf, String)> = HashSet::new();
    let mut canvases: HashMap<PathBuf, Owner> = HashMap::new();
    for f in &found {
        if f.kind == FoundKind::Other {
            continue;
        }
        if let Some(o) = canvas_owner(&f.path, f.size) {
            canvases.insert(f.path.clone(), o);
            continue; // a canvas is nobody's title, so nothing is its canvas or its stem
        }
        let k = key_of(&f.path);
        if f.kind == FoundKind::Audio {
            songs.insert(k.clone());
        }
        titles.insert(k);
    }
    if titles.is_empty() {
        return found;
    }
    // Folders with a title in them or beneath them.
    let mut holds: HashSet<PathBuf> = HashSet::new();
    for f in &found {
        if canvases.contains_key(&f.path) {
            continue;
        }
        let mut d = f.path.parent();
        while let Some(dir) = d {
            if !holds.insert(dir.to_owned()) {
                break;
            }
            d = dir.parent();
        }
    }
    found
        .into_iter()
        .filter(|f| {
            if let Some(o) = canvases.get(&f.path) {
                let owned = if o.base.is_empty() {
                    holds.contains(&o.dir)
                } else {
                    titles.contains(&(o.dir.clone(), o.base.clone()))
                };
                return !owned;
            }
            if f.kind == FoundKind::Other {
                return true;
            }
            let own = key_of(&f.path);
            !stem_owners(&f.path).iter().any(|o| {
                let k = (o.dir.clone(), o.base.clone());
                k != own && songs.contains(&k)
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subtitles::RealFs;

    #[test]
    fn the_scan_leaves_out_stems_and_canvases() {
        let f = |kind, size, name: &str| Found { path: PathBuf::from(format!("/m/{name}")), kind, size };
        let a = FoundKind::Audio;
        let v = FoundKind::Video;
        let mut found: Vec<Found> = [
            "A/Album/01 Song.flac",
            "A/Album/01 Song.vocals.flac",
            "A/Album/01 Song.instrumental.m4a",
            "A/Album/01 Song.stems/drums.wav",
            "A/Album/01 Song.stems/bass.wav",
            "A/Album/stems/01 Song/vocals.wav",
            "A/Album/stems/01 Song.other.mp3",
            "A/Album/02 Second.flac",
            "A/Album/03 Mr. Bass.flac",
            "A/Album/04 Feat. Other.flac",
            "A/Album/Lost.stems/vocals.wav",
            "A/Stems/05 Drums.flac",
            "B/Drums/drums.flac",
            "B/Drums/bass.flac",
        ]
        .iter()
        .map(|n| f(a, 1 << 20, n))
        .collect();
        found.extend(
            [
                "A/Album/01 Song.stem.mp4",
                "A/Album/01 Song.canvas.mp4",
                "A/Album/canvas.mp4",
                "Shows/Show/canvas.webm",
                "Shows/Show/Season 1/S01E01.mkv",
                "Shows/Show/Season 1/S01E01.canvas.mp4",
                "Films/A Film.mkv",
                "Films/Alone.canvas.mp4",
                "Lonely/canvas.mp4",
                "Films/Other/Another Film.mkv",
            ]
            .iter()
            .map(|n| f(v, 1 << 20, n)),
        );
        found.extend(["Films/Big/canvas.mp4", "Films/Big/Feature.mkv"].iter().map(|n| f(v, MAX_CANVAS_SIDECAR + 1, n)));
        found.push(f(FoundKind::Other, 100, "A/Album/01 Song.vocals.m3u"));
        let mut got: Vec<String> = drop_title_extras(found)
            .iter()
            .map(|x| x.path.strip_prefix("/m").expect("under").to_string_lossy().into_owned())
            .collect();
        got.sort();
        let mut want = vec![
            "A/Album/01 Song.flac",
            "A/Album/01 Song.vocals.m3u",
            "A/Album/02 Second.flac",
            "A/Album/03 Mr. Bass.flac",
            "A/Album/04 Feat. Other.flac",
            "A/Album/Lost.stems/vocals.wav",
            "A/Stems/05 Drums.flac",
            "B/Drums/bass.flac",
            "B/Drums/drums.flac",
            "Films/A Film.mkv",
            "Films/Alone.canvas.mp4",
            "Films/Big/Feature.mkv",
            "Films/Big/canvas.mp4",
            "Films/Other/Another Film.mkv",
            "Lonely/canvas.mp4",
            "Shows/Show/Season 1/S01E01.mkv",
        ];
        want.sort_unstable();
        assert_eq!(got, want);
    }

    #[test]
    fn stems_are_found_beside_a_song() {
        let dir = tempfile::tempdir().expect("tmp");
        let w = |rel: &str| {
            let p = dir.path().join(rel);
            std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
            std::fs::write(p, b"x").expect("write");
        };
        for rel in [
            "Song.flac",
            "Song.vocals.flac",
            "Song.stems/drums.wav",
            "stems/Song/bass.wav",
            "stems/Song.no_vocals.mp3",
            "Song.stem.mp4",
            "Song.other.txt",
            "Other.drums.flac",
        ] {
            w(rel);
        }
        let got: Vec<&str> = find_stems(&RealFs, &dir.path().join("Song.flac"), None)
            .iter()
            .map(|s| s.name)
            .collect::<Vec<_>>()
            .into_iter()
            .collect();
        assert_eq!(got, ["vocals", "instrumental", "drums", "bass", "multitrack"]);
        // Uploads come first.
        let up = tempfile::tempdir().expect("tmp");
        std::fs::create_dir_all(up.path().join("stems")).expect("mkdir");
        std::fs::write(up.path().join("stems/vocals.wav"), b"x").expect("write");
        let s = find_stems(&RealFs, &dir.path().join("Song.flac"), Some(up.path()));
        assert!(s[0].uploaded && s[0].name == "vocals");
        assert_eq!(stem_name("Accompaniment"), Some("instrumental"));
        assert_eq!(stem_name("guitar"), None);
    }

    #[test]
    fn owners_by_name() {
        let o = |d: &str, b: &str| Owner { dir: PathBuf::from(d), base: b.into() };
        assert_eq!(stem_owners(Path::new("/a/Song.vocals.flac")), vec![o("/a", "song")]);
        assert_eq!(stem_owners(Path::new("/a/stems/Song.other.mp3")), vec![o("/a/stems", "song"), o("/a", "song")]);
        assert_eq!(stem_owners(Path::new("/a/Song.stems/drums.wav")), vec![o("/a", "song")]);
        assert_eq!(stem_owners(Path::new("/a/stems/Song/vocals.wav")), vec![o("/a", "song")]);
        assert_eq!(
            stem_owners(Path::new("/a/Mr. Bass.flac")),
            vec![o("/a", "mr")],
            "kept as a song unless a song named mr is there"
        );
        assert_eq!(canvas_owner(Path::new("/a/Film.canvas.webm"), 1), Some(o("/a", "film")));
        assert_eq!(canvas_owner(Path::new("/a/canvas.mp4"), 1), Some(o("/a", "")));
        assert_eq!(canvas_owner(Path::new("/a/canvas.mp4"), MAX_CANVAS_SIDECAR + 1), None);
        assert_eq!(canvas_owner(Path::new("/a/canvas.mkv"), 1), None);
    }

    #[test]
    fn canvas_places() {
        let c = canvas_candidates(Path::new("/a/Song.flac"), false, Some(Path::new("/show")));
        let names: Vec<String> = c.iter().map(|p| p.to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(names[0], "/a/Song.canvas.mp4");
        assert_eq!(names[2], "/a/.canvas/Song.mp4");
        assert!(names.contains(&"/a/canvas.webm".to_owned()) && names.contains(&"/show/.canvas/canvas.mp4".to_owned()));
        assert_eq!(canvas_candidates(Path::new("/disc"), true, None)[0], PathBuf::from("/disc/canvas.mp4"));
        assert_eq!(video_ext(b"\0\0\0\x18ftypmp42"), Some(".mp4"));
        assert_eq!(audio_ext(b"fLaC...."), Some(".flac"));
        assert_eq!(canvas_mime("x.WEBM"), "video/webm");
    }

    #[test]
    fn a_canvas_in_the_metadata_folder_is_known_by_its_items_number() {
        let d = tempfile::tempdir().unwrap();
        let deep = d.path().join("Films").join("A show");
        std::fs::create_dir_all(deep.join("too deep")).unwrap();
        for name in
            ["Film [item-12]-canvas.mp4", "Film [item-13]-canvas.txt", "Film-canvas.mp4", ".x [item-14]-canvas.mp4"]
        {
            std::fs::write(d.path().join("Films").join(name), "x").unwrap();
        }
        std::fs::write(deep.join("Episode [item-7]-Canvas.WEBM"), "x").unwrap();
        std::fs::write(deep.join("too deep").join("E [item-8]-canvas.mp4"), "x").unwrap();
        let mut found: Vec<i64> = canvases_in_folder(d.path()).into_keys().collect();
        found.sort_unstable();
        assert_eq!(found, [7, 12]);
    }
}
