// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Subtitle files beside a video, found from a folder listing rather than kept in a database: dropping a file in the
//! folder is enough for it to show up.

use std::path::{Path, PathBuf};

use super::lang::language_from_word;

/// One entry of a folder listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntryInfo {
    /// The file or folder name.
    pub name: String,
    /// A real folder (a link to one is not).
    pub is_dir: bool,
    /// An ordinary file (a link is not).
    pub is_file: bool,
    /// Size in bytes.
    pub size: u64,
}

/// What the finders need from the disk, so they can be tested without one and the library can feed them a cached
/// listing.
pub trait DirFs {
    /// The entries of a folder (at most [`MAX_FOLDER_ENTRIES`]); empty when it can't be read.
    fn list(&self, dir: &Path) -> Vec<DirEntryInfo>;
    /// The first bytes of a file, for checking a name tells the truth.
    fn head(&self, path: &Path) -> Vec<u8>;
}

/// The real disk. Links are never followed.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealFs;

impl DirFs for RealFs {
    fn list(&self, dir: &Path) -> Vec<DirEntryInfo> {
        let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
        rd.take(MAX_FOLDER_ENTRIES)
            .filter_map(Result::ok)
            .filter_map(|e| {
                let meta = std::fs::symlink_metadata(e.path()).ok()?;
                Some(DirEntryInfo {
                    name: e.file_name().to_string_lossy().into_owned(),
                    is_dir: meta.is_dir(),
                    is_file: meta.is_file(),
                    size: meta.len(),
                })
            })
            .collect()
    }

    fn head(&self, path: &Path) -> Vec<u8> {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Ok(f) = std::fs::File::open(path) {
            let _ = f.take(4096).read_to_end(&mut buf);
        }
        buf
    }
}

/// Entries looked through in one folder.
pub const MAX_FOLDER_ENTRIES: usize = 4096;
/// The most subtitle files listed for one video.
pub const MAX_SUBTITLE_FILES: usize = 64;

/// Folders where downloads and rips keep subtitles.
pub const SUBTITLE_FOLDERS: [&str; 4] = ["subs", "subtitles", "sub", "subtitle"];

/// One subtitle file that belongs to a video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleFile {
    /// Where it is.
    pub path: PathBuf,
    /// The format's id: srt, ass, ssa, vtt, sub, idx, sup, sbv, ttml, dfxp, smi, lrc, mks, scc, mpl2, stl, jss, realtext.
    pub format: &'static str,
    /// FFmpeg's name for it, as for a track inside a file.
    pub codec: &'static str,
    /// Two-letter language code when the name gives one ("" when not).
    pub language: String,
    /// Words of the name that are neither a language nor a flag.
    pub title: String,
    /// Marked forced (or foreign).
    pub forced: bool,
    /// For the hard of hearing.
    pub sdh: bool,
    /// Marked default.
    pub default: bool,
}

impl SubtitleFile {
    /// Text the player converts to WebVTT; otherwise it is pictures and is burned in.
    pub fn is_text(&self) -> bool {
        text_codec(self.codec)
    }
}

/// Whether an FFmpeg subtitle codec name is text.
pub fn text_codec(codec: &str) -> bool {
    !matches!(codec, "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle" | "xsub")
}

/// Subtitle formats by extension: (extension, format id, FFmpeg codec).
const FORMATS: [(&str, &str, &str); 24] = [
    ("srt", "srt", "subrip"),
    ("ass", "ass", "ass"),
    ("ssa", "ssa", "ssa"),
    ("vtt", "vtt", "webvtt"),
    ("webvtt", "vtt", "webvtt"),
    ("sub", "sub", "microdvd"),
    ("idx", "idx", "dvd_subtitle"),
    ("sup", "sup", "hdmv_pgs_subtitle"),
    ("pgs", "sup", "hdmv_pgs_subtitle"),
    ("sbv", "sbv", "subrip"),
    ("ttml", "ttml", "ttml"),
    ("ttml2", "ttml", "ttml"),
    ("dfxp", "dfxp", "dfxp"),
    ("smi", "smi", "sami"),
    ("sami", "smi", "sami"),
    ("lrc", "lrc", "text"),
    ("mks", "mks", "subrip"),
    ("scc", "scc", "eia_608"),
    ("mpl", "mpl2", "mpl2"),
    ("stl", "stl", "stl"),
    ("jss", "jss", "jacosub"),
    ("rt", "realtext", "realtext"),
    ("srt", "srt", "subrip"),
    ("srt", "srt", "subrip"),
];

/// Formats whose extension is too common to trust: the start of the file must look like text.
const NEEDS_TEXT_CHECK: [&str; 3] = ["mpl2", "stl", "realtext"];

/// Video file extensions (lower case, no dot).
pub const VIDEO_EXTS: [&str; 24] = [
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "flv", "webm", "ts", "m2ts", "mts", "mpg", "mpeg", "ogv", "3gp", "vob",
    "divx", "asf", "rm", "rmvb", "mxf", "f4v", "iso", "mk3d",
];

/// A file name's extension in lower case without the dot, as Go's `filepath.Ext` reads it: after the last dot.
pub fn ext_of(name: &str) -> &str {
    name.rfind('.').map_or("", |i| &name[i + 1..])
}

fn stem_of(name: &str) -> &str {
    name.rfind('.').map_or(name, |i| &name[..i])
}

/// The format a name's extension says: (id, codec).
pub fn subtitle_format(name: &str) -> Option<(&'static str, &'static str)> {
    let ext = ext_of(name).to_ascii_lowercase();
    FORMATS.iter().find(|(e, _, _)| *e == ext).map(|(_, id, codec)| (*id, *codec))
}

/// Whether a name is a video file.
pub fn is_video(name: &str) -> bool {
    use crate::names::kinds::{FileClass, classify};
    VIDEO_EXTS.contains(&ext_of(name).to_ascii_lowercase().as_str()) || classify(name) == FileClass::Video
}

fn looks_like_text(head: &[u8]) -> bool {
    let head = &head[..head.len().min(512)];
    !head.contains(&0) && head.iter().filter(|&&b| b < 9 || (14..32).contains(&b)).count() * 20 <= head.len()
}

fn is_subtitle_folder(name: &str) -> bool {
    SUBTITLE_FOLDERS.iter().any(|f| f.eq_ignore_ascii_case(name))
}

fn eq_fold(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// The name is this video's, with anything after it left over: `Some(rest)` ("" for none).
/// "Film 2.srt" is not a subtitle of "Film".
pub fn subtitle_suffix(name: &str, stem: &str) -> Option<String> {
    let s = stem_of(name);
    if s.len() < stem.len() || !s.is_char_boundary(stem.len()) || !eq_fold(&s[..stem.len()], stem) {
        return None;
    }
    let rest = &s[stem.len()..];
    let mut chars = rest.chars();
    let Some(first) = chars.next() else { return Some(String::new()) };
    if !"._- [(".contains(first) {
        return None;
    }
    let rest = chars.as_str();
    if rest.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    Some(rest.to_owned())
}

/// This .sub is the data of the .idx beside it, which is what is listed.
fn skipped_vobsub(entries: &[DirEntryInfo], name: &str) -> bool {
    if !ext_of(name).eq_ignore_ascii_case("sub") {
        return false;
    }
    let want = format!("{}.idx", stem_of(name));
    entries.iter().any(|e| eq_fold(&e.name, &want))
}

/// Works out a track's language and kind from what follows the video's name: "en", "eng.forced", "English SDH",
/// "pt-BR.default". None when the file's type is not a subtitle or its content is not what the name says.
pub fn read_subtitle_name(fs: &dyn DirFs, path: &Path, rest: &str) -> Option<SubtitleFile> {
    let name = path.file_name()?.to_string_lossy();
    let (format, codec) = subtitle_format(&name)?;
    if NEEDS_TEXT_CHECK.contains(&format) && !looks_like_text(&fs.head(path)) {
        return None;
    }
    let mut sf = SubtitleFile {
        path: path.to_owned(),
        format,
        codec,
        language: String::new(),
        title: String::new(),
        forced: false,
        sdh: false,
        default: false,
    };
    let mut label: Vec<&str> = Vec::new();
    for w in rest.split(|c| "._ []()".contains(c)).filter(|w| !w.is_empty()) {
        match w.to_lowercase().as_str() {
            "forced" | "foreign" => sf.forced = true,
            "sdh" | "hi" | "cc" | "hearing" => sf.sdh = true,
            "default" => sf.default = true,
            low => {
                if sf.language.is_empty()
                    && let Some(lang) = language_from_word(low)
                {
                    sf.language = lang;
                    continue;
                }
                label.push(w);
            }
        }
    }
    sf.title = label.join(" ");
    Some(sf)
}

/// Lists the subtitle files of a video: beside it with the same name ("Film.en.forced.srt"), and in a Subs folder
/// beside it. A folder of subtitles counts whole when it is named after the video, or when this is the only video
/// beside it. Sorted by path.
pub fn find_subtitles(fs: &dyn DirFs, video: &Path) -> Vec<SubtitleFile> {
    let dir = video.parent().unwrap_or(Path::new(""));
    let base = video.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = stem_of(&base).to_owned();
    let entries = fs.list(dir);
    let videos = entries.iter().filter(|e| !e.is_dir && is_video(&e.name)).count();
    let mut out: Vec<SubtitleFile> = Vec::new();
    let mut add = |folder: &Path, name: &str, rest: &str| {
        if out.len() >= MAX_SUBTITLE_FILES {
            return;
        }
        if let Some(sf) = read_subtitle_name(fs, &folder.join(name), rest) {
            out.push(sf);
        }
    };
    for e in &entries {
        if e.is_dir || !e.is_file || subtitle_format(&e.name).is_none() || skipped_vobsub(&entries, &e.name) {
            continue;
        }
        if let Some(rest) = subtitle_suffix(&e.name, &stem) {
            add(dir, &e.name, &rest);
        }
    }
    for e in &entries {
        if !e.is_dir || !is_subtitle_folder(&e.name) {
            continue;
        }
        let folder = dir.join(&e.name);
        let inner = fs.list(&folder);
        // Subs/<Film name>/English.srt
        for x in inner.iter().filter(|x| x.is_dir && eq_fold(&x.name, &stem)) {
            let sub = folder.join(&x.name);
            let files = fs.list(&sub);
            for f in &files {
                if !f.is_dir && f.is_file && subtitle_format(&f.name).is_some() && !skipped_vobsub(&files, &f.name) {
                    add(&sub, &f.name, stem_of(&f.name));
                }
            }
        }
        for f in &inner {
            if f.is_dir || !f.is_file || subtitle_format(&f.name).is_none() || skipped_vobsub(&inner, &f.name) {
                continue;
            }
            if let Some(rest) = subtitle_suffix(&f.name, &stem) {
                add(&folder, &f.name, &rest);
            } else if videos == 1 {
                add(&folder, &f.name, stem_of(&f.name));
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn write(root: &Path, rel: &str, data: &[u8]) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
        std::fs::write(p, data).expect("write");
    }

    fn by_name(root: &Path, video: &str) -> BTreeMap<String, SubtitleFile> {
        find_subtitles(&RealFs, &root.join(video))
            .into_iter()
            .map(|s| (s.path.strip_prefix(root).expect("inside").to_string_lossy().replace('\\', "/"), s))
            .collect()
    }

    #[test]
    fn finds_subtitles_beside_a_video() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path();
        write(root, "Film.mkv", b"x");
        for n in [
            "Film.srt",
            "Film.en.srt",
            "Film.eng.forced.srt",
            "Film.es.SDH.ass",
            "Film.Dutch.vtt",
            "Film.pt-BR.default.srt",
            "Film 2.srt",
            "Other.srt",
            "Film.en.idx",
            "Film.en.sub",
            "Film.sup",
            "Film.nfo",
            "Subs/Film.fr.srt",
            "Subs/German.srt",
            "Subs/Film/Italian.srt",
            "Film.English Commentary.srt",
        ] {
            write(root, n, b"# VobSub\n");
        }
        let got = by_name(root, "Film.mkv");
        for n in ["Film 2.srt", "Other.srt", "Film.en.sub", "Film.nfo"] {
            assert!(!got.contains_key(n), "{n} is not this film's subtitle");
        }
        let check = |name: &str, lang: &str, forced: bool, sdh: bool, def: bool, codec: &str| {
            let s = got.get(name).unwrap_or_else(|| panic!("no {name} among {:?}", got.keys()));
            assert_eq!(
                (s.language.as_str(), s.forced, s.sdh, s.default, s.codec),
                (lang, forced, sdh, def, codec),
                "{name}"
            );
        };
        check("Film.srt", "", false, false, false, "subrip");
        check("Film.en.srt", "en", false, false, false, "subrip");
        check("Film.eng.forced.srt", "en", true, false, false, "subrip");
        check("Film.es.SDH.ass", "es", false, true, false, "ass");
        check("Film.Dutch.vtt", "nl", false, false, false, "webvtt");
        check("Film.pt-BR.default.srt", "pt", false, false, true, "subrip");
        check("Film.en.idx", "en", false, false, false, "dvd_subtitle");
        check("Film.sup", "", false, false, false, "hdmv_pgs_subtitle");
        check("Subs/Film.fr.srt", "fr", false, false, false, "subrip");
        check("Subs/German.srt", "de", false, false, false, "subrip");
        check("Subs/Film/Italian.srt", "it", false, false, false, "subrip");
        assert_eq!(got["Film.English Commentary.srt"].title, "Commentary");
        assert!(!got["Film.sup"].is_text() && got["Film.srt"].is_text());
    }

    #[test]
    fn a_subs_folder_needs_to_be_this_films() {
        let dir = tempfile::tempdir().expect("tmp");
        write(dir.path(), "One.mkv", b"x");
        write(dir.path(), "Two.mkv", b"x");
        write(dir.path(), "Subs/English.srt", b"x");
        assert!(by_name(dir.path(), "One.mkv").is_empty());
        // The only film beside it: any file in the folder is its.
        std::fs::remove_file(dir.path().join("Two.mkv")).expect("rm");
        assert_eq!(by_name(dir.path(), "One.mkv").len(), 1);
    }

    #[test]
    fn picture_data_is_not_listed_alone_and_odd_names_need_text() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path();
        write(root, "Film.mkv", b"x");
        write(root, "Film.en.sub", &[0, 0, 1, 0xBA]);
        write(root, "Film.en.idx", b"# VobSub index file\n");
        write(root, "Film.stl", &[0, 1, 2, 3, 0, 0]);
        write(root, "Film.rt", b"<window>text</window>");
        let got = by_name(root, "Film.mkv");
        assert!(got.contains_key("Film.en.idx") && !got.contains_key("Film.en.sub") && !got.contains_key("Film.stl"));
        assert_eq!(got["Film.rt"].format, "realtext");
    }

    #[test]
    fn every_label_word_marks_its_kind() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path();
        write(root, "Film.mkv", b"x");
        for n in ["Film.foreign.srt", "Film.hi.srt", "Film.cc.srt", "Film.hearing.srt"] {
            write(root, n, b"x");
        }
        let got = by_name(root, "Film.mkv");
        assert!(got["Film.foreign.srt"].forced && !got["Film.foreign.srt"].sdh);
        for n in ["Film.hi.srt", "Film.cc.srt", "Film.hearing.srt"] {
            assert!(got[n].sdh && !got[n].forced && got[n].language.is_empty(), "{n}");
        }
    }

    #[test]
    fn every_subtitle_folder_name_is_looked_in() {
        for folder in ["subs", "Subtitles", "sub", "SUBTITLE"] {
            let dir = tempfile::tempdir().expect("tmp");
            write(dir.path(), "Film.mkv", b"x");
            write(dir.path(), &format!("{folder}/Film.fr.srt"), b"x");
            assert_eq!(by_name(dir.path(), "Film.mkv").len(), 1, "{folder}");
        }
    }

    #[test]
    fn every_listed_type_is_known() {
        for n in [
            "a.srt", "a.ass", "a.ssa", "a.vtt", "a.sub", "a.idx", "a.sup", "a.pgs", "a.sbv", "a.ttml", "a.dfxp",
            "a.smi", "a.lrc", "a.mks", "a.scc", "a.mpl", "a.stl", "a.jss", "a.rt",
        ] {
            assert!(subtitle_format(n).is_some(), "{n}");
        }
        assert!(subtitle_format("a.txt").is_none());
    }
}
