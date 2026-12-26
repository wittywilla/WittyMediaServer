// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Title and year from a file or folder name (LIB-027), and from a commercial's file name (LIB-028).

use regex_lite::Regex;
use std::sync::LazyLock;

fn re(p: &str) -> Regex {
    // The patterns below are fixed and tested, so a failure here is a bug caught by the first test run.
    #[allow(clippy::expect_used)]
    Regex::new(p).expect("fixed pattern")
}

static YEAR: LazyLock<Regex> = LazyLock::new(|| re(r"^(.*?)[\s._(\[-]+((?:19|20)\d{2})[\s._)\]-]*(.*)$"));
static JUNK: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)[\s._-]*(1080p|2160p|720p|480p|4k|uhd|bluray|blu-ray|bdrip|brrip|dvdrip|dvd|web-?dl|webrip|hdtv|x264|x265|h\.?264|h\.?265|hevc|aac|ac3|dts|remux|proper|repack|extended|unrated|directors?\.?cut|multi|dual|hdr|dv)\b.*$",
    )
});
static SPACERS: LazyLock<Regex> = LazyLock::new(|| re(r"[._]+"));
static WS: LazyLock<Regex> = LazyLock::new(|| re(r"\s+"));
static CATALOG: LazyLock<Regex> = LazyLock::new(|| re(r"^\d{3,}([A-Z][a-z])"));
static RELEASE_TAG: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)(?:^|[\s._-])(?:\d{3,4}p|4k|uhd|blu-?ray|b[dr]rip|dvdrip|web-?dl|webrip|hdtv|[xh][._]?26[45]|hevc|aac|ac3|ddp?[\s._]?\d|dts|remux|hdr)(?:$|[\s._-])",
    )
});
static CLIP_YEAR: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|[^\d])((?:19|20)\d{2})(?:$|[^\d])"));

/// The regex helper other modules in this crate use for their own fixed patterns.
pub(crate) fn fixed(p: &str) -> Regex {
    re(p)
}

/// The extension of a name, with its dot ("" when there is none), like Go's `filepath.Ext`.
pub fn ext_of(name: &str) -> &str {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match base.rfind('.') {
        Some(i) => &base[i..],
        None => "",
    }
}

/// The name without its extension.
pub fn strip_ext(name: &str) -> &str {
    &name[..name.len() - ext_of(name).len()]
}

/// The last part of a path, whatever separator it uses.
pub fn base_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Whether `ext` (with its dot) is the extension of a file a library holds. Only the names people
/// really leave on: a title's last word can be a rarer extension ("The.Nut", "It"), and a title
/// losing a word is a worse mistake than one keeping ".rm" on its end. A number is never one: it is the end of "H.265"
/// or "Vol.2", though FFmpeg names endings such as ".265".
pub fn is_file_ext(ext: &str) -> bool {
    if ext.len() > 1 && ext[1..].bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    matches!(
        ext.to_ascii_lowercase().as_str(),
        ".mkv"
            | ".mp4"
            | ".m4v"
            | ".mov"
            | ".avi"
            | ".wmv"
            | ".ts"
            | ".m2ts"
            | ".mts"
            | ".webm"
            | ".flv"
            | ".mpg"
            | ".mpeg"
            | ".vob"
            | ".ogv"
            | ".3gp"
            | ".divx"
            | ".rmvb"
            | ".asf"
            | ".iso"
            | ".img"
            | ".mp3"
            | ".flac"
            | ".m4a"
            | ".m4b"
            | ".aac"
            | ".ogg"
            | ".oga"
            | ".opus"
            | ".wav"
            | ".wma"
            | ".aiff"
            | ".aif"
            | ".alac"
            | ".ape"
            | ".wv"
            | ".mka"
            | ".dsf"
            | ".cbz"
            | ".epub"
            | ".pdf"
            | ".cbr"
            | ".cb7"
            | ".cbt"
            | ".mobi"
            | ".azw3"
    ) || super::kinds::classify(&format!("x{ext}")) == super::kinds::FileClass::Video
}

/// Title and year from a file or folder name, with release junk removed: resolution, codec,
/// source and audio tags, release groups; dots and underscores become spaces. The year is the
/// first four-digit year in brackets, dots, dashes or spaces. A catalogue number stuck to the
/// title is dropped, and a name in all capitals is put in title case.
pub fn parse_name(name: &str) -> (String, Option<i32>) {
    let mut n: String = if is_file_ext(ext_of(name)) { strip_ext(name).to_string() } else { name.to_string() };
    n = CATALOG.replace(&n, "$1").into_owned();
    // A name some tools shortened, with " ... " where the middle was: what follows is the release's tags.
    for cut in [" ... ", "\u{2026}"] {
        if let Some(i) = n.find(cut)
            && i > 0
        {
            n.truncate(i);
        }
    }
    let mut year = None;
    if let Some(m) = YEAR.captures(&n) {
        let before = m.get(1).map_or("", |g| g.as_str());
        if !before.trim().is_empty() {
            year = m.get(2).and_then(|g| g.as_str().parse().ok());
            let before = before.to_string();
            n = before;
        }
    }
    n = JUNK.replace(&n, "").into_owned();
    n = SPACERS.replace_all(&n, " ").into_owned();
    n = n.trim_matches([' ', '-', '(', ')', '[', ']']).to_string();
    n = WS.replace_all(&n, " ").into_owned();
    if n.is_empty() {
        n = if is_file_ext(ext_of(name)) { strip_ext(name).to_string() } else { name.to_string() };
    }
    // DVD rips are often ALL CAPS volume labels.
    if n == n.to_uppercase() && n.len() > 3 {
        n = title_case(&n.to_lowercase());
    }
    (n, year)
}

/// A commercial's name from its file. All of the name is the title: in "1999 Toyota 2000 Sale"
/// the second year is part of what it is called. The year is the first one in it.
pub fn clip_name(name: &str) -> (String, Option<i32>) {
    let n = if is_file_ext(ext_of(name)) { strip_ext(name) } else { name };
    let year = CLIP_YEAR.captures(n).and_then(|m| m.get(1)).and_then(|g| g.as_str().parse().ok());
    let spaced = SPACERS.replace_all(n, " ");
    let spaced = WS.replace_all(spaced.trim(), " ").into_owned();
    if spaced.is_empty() {
        return parse_name(name);
    }
    (spaced, year)
}

/// What a library calls a file before anything else is known: a commercial keeps its whole name.
pub fn item_name(commercials: bool, base: &str) -> (String, Option<i32>) {
    if commercials { clip_name(base) } else { parse_name(base) }
}

/// A name's words, with "H.264" and "5.1" whole.
static WORDS: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b[hx]\.26[456]\b|\b\d\.\d\b|[^\s._]+"));

/// What titles in one folder are called when their names would all give `title`: each keeps the part of its file's
/// name the others don't have, as in "Harbour Lights - HEVC". One whose name has nothing more keeps the title alone.
/// `files` are the files' names. Files that differ in their ending alone are told apart by that.
pub fn told_apart(title: &str, year: Option<i32>, files: &[&str]) -> Vec<String> {
    let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let stems: Vec<String> = files.iter().map(|f| super::strip_id_tags(strip_ext(f))).collect();
    let words: Vec<Vec<&str>> =
        stems.iter().map(|s| WORDS.find_iter(s).map(|m| m.as_str()).collect::<Vec<_>>()).collect();
    let least = words.iter().map(Vec::len).min().unwrap_or(0);
    let alike = |at: &dyn Fn(&[&str]) -> String| {
        let mut all = words.iter().map(|w| at(w));
        let first = all.next();
        all.all(|w| Some(w) == first)
    };
    let start = (0..least).take_while(|n| alike(&|w| bare(w[*n]))).count();
    let end = (0..least - start).take_while(|n| alike(&|w| bare(w[w.len() - 1 - *n]))).count();
    let titles: Vec<String> = WORDS.find_iter(title).map(|m| bare(m.as_str())).collect();
    let year = year.map(|y| y.to_string());
    let own = |w: &Vec<&str>| {
        let mut rest = &w[start..w.len() - end];
        // Written another way, a name begins with the title all the same.
        if start == 0 && rest.len() >= titles.len() && rest.iter().zip(&titles).all(|(a, b)| bare(a) == *b) {
            rest = &rest[titles.len()..];
        }
        let kept: Vec<&str> = rest.iter().copied().filter(|w| year.as_deref() != Some(bare(w).as_str())).collect();
        let edges =
            |c: char| c.is_whitespace() || matches!(c, '-' | '\u{2013}' | '(' | ')' | '[' | ']' | '{' | '}' | ',');
        kept.join(" ").trim_matches(edges).to_owned()
    };
    let mut parts: Vec<String> = words.iter().map(own).collect();
    let mut seen = std::collections::HashSet::new();
    if !parts.iter().all(|p| seen.insert(p.to_lowercase())) {
        for (part, file) in parts.iter_mut().zip(files) {
            let ending = ext_of(file).trim_start_matches('.').to_uppercase();
            *part = if part.is_empty() { ending } else { format!("{part} {ending}") };
        }
    }
    parts.iter().map(|p| if p.is_empty() { title.to_owned() } else { format!("{title} - {p}") }).collect()
}

/// Whether a title is really a release's file name: release tags (WEB-DL, H.265, 1080p) after
/// words joined by dots or underscores, or with no spaces at all. "Dr. No" is a title.
pub fn release_name(s: &str) -> bool {
    if !RELEASE_TAG.is_match(s) {
        return false;
    }
    s.matches('.').count() + s.matches('_').count() >= 3 || !s.trim().contains(' ')
}

/// Capitalise the first letter of each word.
pub fn title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A title for sorting: "The", "A" and "An" at the start are dropped.
pub fn sort_title(t: &str) -> String {
    for a in ["the ", "a ", "an "] {
        if t.len() >= a.len() && t.is_char_boundary(a.len()) && t[..a.len()].eq_ignore_ascii_case(a) {
            return t[a.len()..].trim().to_string();
        }
    }
    t.to_string()
}

pub(crate) fn collapse_ws(s: &str) -> String {
    WS.replace_all(s, " ").into_owned()
}

pub(crate) fn dots_to_spaces(s: &str) -> String {
    SPACERS.replace_all(s, " ").into_owned()
}

pub(crate) fn junk_cut(s: &str) -> String {
    JUNK.replace(s, "").into_owned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn titles_that_would_be_the_same_keep_what_tells_them_apart() {
        /// A title, its year, the files that would be called so, and what each is called then.
        type Case<'a> = (&'a str, Option<i32>, &'a [&'a str], &'a [&'a str]);
        let cases: [Case; 6] = [
            (
                "Harbour Lights sample",
                None,
                &["Harbour Lights sample - H.264.mp4", "Harbour Lights sample - HEVC.mkv"],
                &["Harbour Lights sample - H.264", "Harbour Lights sample - HEVC"],
            ),
            (
                "Harbour Lights",
                Some(2004),
                &["Harbour.Lights.2004.1080p.x264.mkv", "Harbour.Lights.2004.2160p.x264.mkv"],
                &["Harbour Lights - 1080p", "Harbour Lights - 2160p"],
            ),
            (
                "Harbour Lights",
                Some(2004),
                &["Harbour Lights (2004).mkv", "Harbour Lights (2004) - 4K.mkv"],
                &["Harbour Lights", "Harbour Lights - 4K"],
            ),
            (
                "Harbour Lights",
                None,
                &["Harbour Lights.mkv", "Harbour Lights.mp4"],
                &["Harbour Lights - MKV", "Harbour Lights - MP4"],
            ),
            (
                "Harbour Lights",
                None,
                &["Harbour Lights.mkv", "Harbour_Lights_DVD.mkv"],
                &["Harbour Lights", "Harbour Lights - DVD"],
            ),
            // The folder gave the title.
            (
                "Harbour Lights",
                Some(2004),
                &["first cut.mkv", "second cut.mkv"],
                &["Harbour Lights - first", "Harbour Lights - second"],
            ),
        ];
        for (title, year, files, want) in cases {
            assert_eq!(told_apart(title, year, files), want, "{files:?}");
        }
    }

    #[test]
    fn parse_name_cases() {
        let cases = [
            ("8707Dr.Story.The.Treeline.iso", "Dr Story The Treeline", None),
            ("8707Dr.Story.The.Treeline", "Dr Story The Treeline", None),
            ("The.Lantern.Keeper.1999.1080p.BluRay.x264.mkv", "The Lantern Keeper", Some(1999)),
            ("Some.Movie.Title", "Some Movie Title", None),
            ("The Paper Lantern (2011)", "The Paper Lantern", Some(2011)),
            ("SWAMPTALE_2", "Swamptale 2", None),
            ("1917.2019.mkv", "1917", Some(2019)),
            ("Quiet_Pier_[1987]_WEB-DL_AAC", "Quiet Pier", Some(1987)),
            ("Harbour Lights-2004-HEVC", "Harbour Lights", Some(2004)),
        ];
        for (input, title, year) in cases {
            assert_eq!(parse_name(input), (title.to_string(), year), "{input}");
        }
    }

    #[test]
    fn junk_and_shortened_names() {
        assert_eq!(parse_name("Quiet.Harbour.Lights.2004.REMUX.HDR.DV.mkv").0, "Quiet Harbour Lights");
        assert_eq!(parse_name("A Long Title ... WEB-DL.DD.5.1.H.265-GRP").0, "A Long Title");
        assert_eq!(parse_name("Name\u{2026}tags").0, "Name");
        assert_eq!(parse_name("Harbour Lights - H.265").0, "Harbour Lights", "not cut inside the tag");
        assert_eq!(parse_name("Harbour Songs Vol.2").0, "Harbour Songs Vol 2");
        assert!(!is_file_ext(".265") && !is_file_ext(".264") && is_file_ext(".mkv"));
        assert_eq!(parse_name("[2011]").0, "2011", "nothing but a year is the title");
    }

    #[test]
    fn clip_name_keeps_the_whole_name() {
        for (input, want) in [
            ("2000 Hearthside 2000 Clearance Sale Commercial.mp4", "2000 Hearthside 2000 Clearance Sale Commercial"),
            ("2000 2000 Flushes Cleaner Full Commercial", "2000 2000 Flushes Cleaner Full Commercial"),
            ("Big_Meadow_Bunny.trailer.ogv", "Big Meadow Bunny trailer"),
            ("Copying Is Not Theft.webm", "Copying Is Not Theft"),
        ] {
            assert_eq!(clip_name(input).0, want);
        }
        assert_eq!(clip_name("2000 Olympic Edition Regal 2001 Buick").1, Some(2000), "the first year");
        assert_eq!(clip_name("Copying Is Not Theft").1, None);
        assert_eq!(clip_name("20000 Leagues Toy Commercial").1, None);
    }

    #[test]
    fn sorting_and_release_names() {
        assert_eq!(sort_title("The Paper Lantern"), "Paper Lantern");
        assert_eq!(sort_title("An Quiet Pier"), "Quiet Pier");
        assert_eq!(sort_title("Anthem"), "Anthem");
        assert!(release_name("Invasion.of.the.Body.WEB-DL.H.265-GRP"));
        assert!(!release_name("Dr. No"));
    }
}
