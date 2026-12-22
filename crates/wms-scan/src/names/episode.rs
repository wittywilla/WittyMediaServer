// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Show, season and episode numbers from a path (LIB-025, LIB-026).

use super::ids::strip_id_tags;
use super::title::{collapse_ws, dots_to_spaces, fixed, junk_cut, parse_name, strip_ext};
use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// What a file's name and folders say about an episode.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EpisodeRef {
    /// From the show's folder (or from the file name when there is none).
    pub show: String,
    /// A year in the show's folder name.
    pub show_year: Option<i32>,
    /// The folder that groups the show's files.
    pub show_dir: PathBuf,
    /// Season number; 0 for a specials or extras folder.
    pub season: u32,
    /// First (or only) episode.
    pub episode: u32,
    /// Last episode of a multi-episode file (`S01E01E02`, `S01E01-E02`, `1x05-06`).
    pub episode_end: Option<u32>,
    /// The episode's title as far as the name says it.
    pub title: String,
    /// The file only had an episode number counted across the whole show ("Show - 012"), as
    /// anime releases do. The season is 1 then, and the show's own numbering can be found later.
    pub absolute: bool,
}

static SXE: LazyLock<Regex> = LazyLock::new(|| {
    fixed(r"(?i)(?:^|[^a-z0-9])s(\d{1,2})[ ._-]*e(\d{1,3})(?:(?:[ ._-]*-[ ._-]*|[ ._]*)e?(\d{1,3})\b)?")
});
static X: LazyLock<Regex> =
    LazyLock::new(|| fixed(r"(?i)(?:^|[^a-z0-9])(\d{1,2})x(\d{2,3})(?:-(\d{2,3}))?(?:[^0-9]|$)"));
static EP_ONLY: LazyLock<Regex> =
    LazyLock::new(|| fixed(r"(?i)(?:^|[^a-z0-9])(?:episode|ep|e)[ ._-]*(\d{1,3})(?:[^0-9]|$)"));
static LEAD_NUM: LazyLock<Regex> = LazyLock::new(|| fixed(r"^(\d{1,3})(?:[ ._-]+|$)"));
static SEASON_DIR: LazyLock<Regex> =
    LazyLock::new(|| fixed(r"(?i)^(?:season|series|staffel|saison|temporada)[ ._-]*(\d{1,3})$|^s(\d{1,2})$"));
static SPECIALS_DIR: LazyLock<Regex> = LazyLock::new(|| fixed(r"(?i)^(specials?|extras?)$"));
static TRAILING_SEP: LazyLock<Regex> = LazyLock::new(|| fixed(r"^[\s._-]+|[\s._-]+$"));
static ABS: LazyLock<Regex> = LazyLock::new(|| {
    fixed(r"^(.*?\S)[ ._]+(?:-[ ._]+)?(?:#|ep?[ ._]?)?(\d{1,4})(?:v\d)?(?:[ ._]*(?:[\[(].*)?|[ ._]+-[ ._]+(.*))$")
});
static BRACKET_TAG: LazyLock<Regex> = LazyLock::new(|| fixed(r"\[[^\]]*\]"));

/// Whether a folder name is a season folder: season, series, staffel, saison or temporada with
/// a number, or `s1`. Returns the number.
pub fn season_dir_number(name: &str) -> Option<u32> {
    let m = SEASON_DIR.captures(name)?;
    m.get(1).or_else(|| m.get(2)).and_then(|g| g.as_str().parse().ok())
}

/// Whether a folder name is a specials or extras folder (season zero).
pub fn is_specials_dir(name: &str) -> bool {
    SPECIALS_DIR.is_match(name)
}

fn num(s: Option<regex_lite::Match<'_>>) -> u32 {
    s.and_then(|m| m.as_str().parse().ok()).unwrap_or(0)
}

/// Reads show, season and episode from a path. Layouts it understands:
///
/// ```text
/// Show Name (2002)/Season 02/Show Name - S02E01 - Title.mkv
/// Show Name/Show.Name.S02E01.Title.1080p.mkv
/// Show Name/2x01 - Title.mkv
/// Show.Name.S02E01.mkv                       (no folder)
/// ```
///
/// `None` when the name doesn't look like an episode (a film, or a year that isn't a number).
pub fn parse_episode(root: &Path, path: &Path) -> Option<EpisodeRef> {
    let rel = path.strip_prefix(root).ok().map(Path::to_path_buf).filter(|r| r.components().count() > 0);
    let rel = rel.unwrap_or_else(|| PathBuf::from(path.file_name().unwrap_or_default()));
    let mut parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let file = parts.pop().unwrap_or_default();
    let mut dirs = parts;
    let mut name = strip_ext(&file).to_string();
    // An id in a folder's name is for matching, not part of the show's name.
    for d in &mut dirs {
        *d = strip_id_tags(d);
    }

    let mut season_from_dir: Option<u32> = None;
    if let Some(last) = dirs.last() {
        if let Some(n) = season_dir_number(last) {
            season_from_dir = Some(n);
        } else if is_specials_dir(last) {
            season_from_dir = Some(0);
        }
    }

    let mut r = EpisodeRef::default();
    let mut matched = false;
    let mut title_from = 0usize;
    let mut prefix = String::new();
    if let Some(m) = SXE.captures(&name) {
        let (g0, g1, g2) = (m.get(0)?, m.get(1), m.get(2)?);
        r.season = num(g1);
        r.episode = num(Some(g2));
        title_from = g0.end();
        if let Some(g3) = m.get(3) {
            if sxe_range_end(&name, g2.end(), g3.start(), g3.end()) {
                r.episode_end = g3.as_str().parse().ok();
            } else {
                title_from = g2.end(); // a number that starts the title ("S01E05 - 80's Cats"), not the end of a range
            }
        }
        prefix = name[..g0.start()].to_string();
        matched = true;
    } else if let Some(m) = X.captures(&name) {
        let (g0, g2) = (m.get(0)?, m.get(2)?);
        r.season = num(m.get(1));
        r.episode = num(Some(g2));
        let g3 = m.get(3);
        if g3.is_some() {
            r.episode_end = g3.and_then(|g| g.as_str().parse().ok());
        }
        let mut end = g0.end();
        let after_numbers = g3.map_or(end > g2.end(), |g| end > g.end());
        if after_numbers && end > 0 && !name.as_bytes()[end - 1].is_ascii_digit() {
            end -= 1; // the trailing non-digit belongs to the title
        }
        prefix = name[..g0.start()].to_string();
        title_from = end;
        matched = true;
    } else if let Some(sd) = season_from_dir {
        if let Some(m) = EP_ONLY.captures(&name) {
            let (g0, g1) = (m.get(0)?, m.get(1)?);
            r.season = sd;
            r.episode = num(Some(g1));
            prefix = name[..g0.start()].to_string();
            title_from = g1.end();
            matched = true;
        } else if let Some(m) = LEAD_NUM.captures(&name) {
            r.season = sd;
            r.episode = num(m.get(1));
            title_from = m.get(0)?.end();
            matched = true;
        }
    }
    if !matched {
        // Last resort: anime-style absolute numbering.
        let bare = BRACKET_TAG.replace_all(&name, " ").trim().to_string();
        if let Some(m) = ABS.captures(&bare) {
            let n = num(m.get(2));
            if n > 0 && !(1900..=2099).contains(&n) {
                // never mistake a year for an episode
                r.season = 1;
                r.episode = n;
                r.absolute = true;
                prefix = m.get(1).map_or("", |g| g.as_str()).to_string();
                title_from = name.len();
                matched = true;
                if let Some(t) = m.get(3)
                    && !t.as_str().is_empty()
                {
                    r.title = clean_episode_title(t.as_str());
                }
                name = bare;
            }
        }
    }
    if !matched {
        return None;
    }
    if r.episode_end.is_some_and(|e| e <= r.episode) {
        r.episode_end = None;
    }
    if title_from < name.len() && name.is_char_boundary(title_from) {
        r.title = clean_episode_title(&name[title_from..]);
    }

    // The show is the first folder under the root, unless that folder is a season folder (then
    // the file name's start names it).
    let mut show_dirs: &[String] = &dirs;
    if let Some(last) = show_dirs.last()
        && (season_dir_number(last).is_some() || is_specials_dir(last))
    {
        show_dirs = &show_dirs[..show_dirs.len() - 1];
    }
    if let Some(first) = show_dirs.first() {
        r.show_dir = root.join(first);
        let cleaned = BRACKET_TAG.replace_all(first, " ").trim().to_string();
        (r.show, r.show_year) = parse_name(&cleaned);
    } else {
        let p = clean_episode_title(&prefix);
        if p.is_empty() {
            return None;
        }
        (r.show, r.show_year) = parse_name(&p);
        r.show_dir = root.join(&r.show);
    }
    Some(r)
}

/// Whether the number after an SxxEyy (`name[start..end]`, the episode ending at `ep_end`) ends a
/// range of episodes: E05E06, E05-E06, E05-06. A number set apart by spaces ("S01E05 - 100 Days")
/// or running on into a word ("S01E05 - 80's Cats") starts the title instead.
fn sxe_range_end(name: &str, ep_end: usize, start: usize, end: usize) -> bool {
    if end < name.len() {
        let rest = &name[end..];
        if let Some(c) = rest.chars().next()
            && (c == '\'' || c.is_ascii_alphabetic() || c == '\u{2019}')
        {
            return false;
        }
    }
    let sep = &name[ep_end..start];
    sep.contains(['e', 'E']) || sep.trim_matches(['.', '_']) == "-"
}

/// Strips separators and release junk from the text after the episode number. Dots are kept when
/// the title already uses spaces ("Operation - C.A.T.S"), otherwise they are word separators.
pub fn clean_episode_title(t: &str) -> String {
    let mut t = junk_cut(t);
    if t.contains(' ') {
        t = t.replace('_', " ");
    } else {
        t = dots_to_spaces(&t);
    }
    let t = TRAILING_SEP.replace_all(&t, "").into_owned();
    collapse_ws(&t)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    struct Case(&'static str, &'static str, u32, u32, Option<u32>, &'static str);

    #[test]
    fn episode_forms() {
        let root = Path::new("/media/tv");
        let cases = [
            Case(
                "Garden Patrol Kids/Season 2/Garden Patrol - Kids - S02E01 - Operation - C.A.T.S WEBDL-1080p.mkv",
                "Garden Patrol Kids",
                2,
                1,
                None,
                "Operation - C.A.T.S",
            ),
            Case(
                "Garden Patrol Kids/Season 2/Garden Patrol - Kids - S02E15-E16 - Operation - T.H.E.-S.H.O.G.U.N + Operation - C.O.L.L.E.G.E WEBDL-1080p.mkv",
                "Garden Patrol Kids",
                2,
                15,
                Some(16),
                "Operation - T.H.E.-S.H.O.G.U.N + Operation - C.O.L.L.E.G.E",
            ),
            Case(
                "The Quiet Office (2005)/The.Quiet.Office.S03E10.A.Holiday.Party.720p.WEB-DL.mkv",
                "The Quiet Office",
                3,
                10,
                None,
                "A Holiday Party",
            ),
            Case("Lost Ships/2x05 - ...And Found.avi", "Lost Ships", 2, 5, None, "And Found"),
            Case("Skyline/Season 1/05 - Safe.mkv", "Skyline", 1, 5, None, "Safe"),
            Case("Skyline/Specials/Episode 2 - Here's How It Was.mkv", "Skyline", 0, 2, None, "Here's How It Was"),
            Case("Breaking.Ground.S01E01E02.Pilot.mkv", "Breaking Ground", 1, 1, Some(2), "Pilot"),
            Case("Show/Season 01/Show.s01e03.mkv", "Show", 1, 3, None, ""),
            Case("Show/Season 3/ep 12.mkv", "Show", 3, 12, None, ""),
            Case("Show/s2/episode 7.mkv", "Show", 2, 7, None, ""),
            // A title that starts with a number isn't the end of a range.
            Case(
                "Dinosaur Rail/Season 1/Dinosaur Rail - S01E05 - 80's Cats.mkv",
                "Dinosaur Rail",
                1,
                5,
                None,
                "80's Cats",
            ),
            Case("Show/Season 1/Show - S01E05 - 100 Days.mkv", "Show", 1, 5, None, "100 Days"),
            Case("Show/Season 1/Show.S01E05-06.Two.Parter.mkv", "Show", 1, 5, Some(6), "Two Parter"),
            Case("Show/Season 1/Show 1x05-06 Two.mkv", "Show", 1, 5, Some(6), "Two"),
            // Anime-style absolute numbering
            Case("[GroupA] Meadow Song - 012 [1080p].mkv", "Meadow Song", 1, 12, None, ""),
            Case("Star Rider/Star Rider - 05v2.mkv", "Star Rider", 1, 5, None, ""),
            Case("[Group] Sea Chase/Sea Chase - 1071 - The Gear 5.mkv", "Sea Chase", 1, 1071, None, "The Gear 5"),
        ];
        for Case(path, show, season, ep, end, title) in cases {
            let r = parse_episode(root, &root.join(path)).unwrap_or_else(|| panic!("{path}: not recognised"));
            assert_eq!(
                (r.show.as_str(), r.season, r.episode, r.episode_end, r.title.as_str()),
                (show, season, ep, end, title),
                "{path}"
            );
        }
    }

    #[test]
    fn absolute_is_flagged_and_other_forms_are_not() {
        let root = Path::new("/m");
        let r = parse_episode(root, &root.join("Star Rider - 05.mkv")).unwrap();
        assert!(r.absolute && r.season == 1 && r.episode == 5);
        let r = parse_episode(root, &root.join("Show/Season 1/Show.S01E02.mkv")).unwrap();
        assert!(!r.absolute);
    }

    #[test]
    fn films_and_years_are_not_episodes() {
        let root = Path::new("/media/tv");
        assert!(parse_episode(root, &root.join("Movies/Swamptale (2001).mkv")).is_none());
        if let Some(r) = parse_episode(root, &root.join("Hover Racer 2049.mkv")) {
            assert_ne!(r.episode, 2049);
        }
    }

    #[test]
    fn season_folder_names() {
        for (n, want) in [
            ("Season 2", Some(2)),
            ("series 03", Some(3)),
            ("Staffel 1", Some(1)),
            ("Saison 4", Some(4)),
            ("Temporada 5", Some(5)),
            ("S6", Some(6)),
            ("Seasons", None),
        ] {
            assert_eq!(season_dir_number(n), want, "{n}");
        }
        assert!(is_specials_dir("Specials") && is_specials_dir("extra") && !is_specials_dir("Season 1"));
    }

    #[test]
    fn show_ids_and_year_come_from_the_folder() {
        let root = Path::new("/m");
        let r = parse_episode(root, &root.join("The Quiet Office (2005) [tvdbid-77]/Season 3/x S03E10.mkv")).unwrap();
        assert_eq!((r.show.as_str(), r.show_year), ("The Quiet Office", Some(2005)));
        assert_eq!(r.show_dir, root.join("The Quiet Office (2005)"));
    }
}
