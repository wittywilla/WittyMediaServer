// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A film split across several files (LIB-024): "A CD1.avi" and "A CD2.avi", "Film Part 1" and
//! "Film Part 2", a part number after the year. One title, played as one stream.

use super::title::{ext_of, fixed, strip_ext};
use regex_lite::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The most parts a film may have.
pub const MAX_PARTS: u32 = 16;

// CD, DVD and disc mean what they say. "Part" is a word titles also use ("Night Falls Part 2" is a
// sequel), so it only counts run together ("part2") or after a year, which ends a title.
static MARKER: LazyLock<Regex> = LazyLock::new(|| fixed(r"(?i)^(.*?)[\s._-]*(?:cd|dvd|dis[ck])[\s._-]*(\d{1,2})$"));
static WORD: LazyLock<Regex> = LazyLock::new(|| fixed(r"(?i)^(.*?)[\s._-]*(?:part|pt)(\d{1,2})$"));
static AFTER_YEAR: LazyLock<Regex> =
    LazyLock::new(|| fixed(r"(?i)^(.*(?:19|20)\d{2}\)?.*?)[\s._-]+(?:part|pt)[\s._-]*(\d{1,2})$"));
static EPISODE: LazyLock<Regex> = LazyLock::new(|| fixed(r"(?i)\bs\d{1,3}\s*e\d{1,4}\b|\b\d{1,2}x\d{2,3}\b"));

/// Reads a part marker at the end of a name without its extension: the name without the marker
/// (lower case, for comparing) and the part number. An episode split in two is two episodes, so
/// a name with an episode number has no parts.
pub fn part_of(stem: &str) -> Option<(String, u32)> {
    if EPISODE.is_match(stem) {
        return None;
    }
    for re in [&*MARKER, &*WORD, &*AFTER_YEAR] {
        if let Some(m) = re.captures(stem) {
            let before = m.get(1).map_or("", |g| g.as_str());
            if before.trim().is_empty() {
                continue;
            }
            let n: u32 = m.get(2).and_then(|g| g.as_str().parse().ok()).unwrap_or(0);
            if (1..=MAX_PARTS).contains(&n) {
                return Some((before.to_lowercase(), n));
            }
        }
    }
    None
}

/// A film made of several files, first part first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stack {
    /// The parts in order: 1, 2, 3 with no gap.
    pub parts: Vec<PathBuf>,
}

/// Finds the films split across files in a list of video files. Parts must be in one folder,
/// share a name and an extension, and run 1, 2, 3 with no gap; anything else stays separate
/// files. The result lists each stack once, with its parts in order.
pub fn find_stacks(files: &[PathBuf]) -> Vec<Stack> {
    type Key = (PathBuf, String, String);
    let mut groups: HashMap<Key, BTreeMap<u32, &PathBuf>> = HashMap::new();
    for f in files {
        let Some(base) = f.file_name().map(|b| b.to_string_lossy().into_owned()) else { continue };
        let ext = ext_of(&base).to_ascii_lowercase();
        if let Some((name, n)) = part_of(strip_ext(&base)) {
            let dir = f.parent().map(Path::to_path_buf).unwrap_or_default();
            groups.entry((dir, name, ext)).or_default().insert(n, f);
        }
    }
    let mut out = Vec::new();
    for g in groups.values() {
        if g.len() < 2 {
            continue;
        }
        let run = (1..).take_while(|n| g.contains_key(n)).count();
        if run < 2 || run != g.len() {
            continue;
        }
        out.push(Stack { parts: g.values().map(|p| (*p).clone()).collect() });
    }
    out.sort_by(|a, b| a.parts.cmp(&b.parts));
    out
}

/// What a scan keeps of a list of video files: the first part of each split film, with the later
/// parts left out because they play with it.
pub fn drop_later_parts(files: &[PathBuf]) -> Vec<PathBuf> {
    let later: HashSet<PathBuf> = find_stacks(files).into_iter().flat_map(|s| s.parts.into_iter().skip(1)).collect();
    files.iter().filter(|f| !later.contains(*f)).cloned().collect()
}

/// The files of a split film, first part first, when `path` is its first part and `siblings` (the
/// file names in its folder) hold the rest. Any other file is just itself.
pub fn stacked_parts(path: &Path, siblings: &[String]) -> Vec<PathBuf> {
    let Some(base) = path.file_name().map(|b| b.to_string_lossy().into_owned()) else {
        return vec![path.to_path_buf()];
    };
    let ext = ext_of(&base).to_string();
    let Some((name, 1)) = part_of(strip_ext(&base)) else { return vec![path.to_path_buf()] };
    let dir = path.parent().unwrap_or(Path::new(""));
    let mut found: BTreeMap<u32, PathBuf> = BTreeMap::new();
    for s in siblings {
        if !ext_of(s).eq_ignore_ascii_case(&ext) {
            continue;
        }
        if let Some((other, m)) = part_of(strip_ext(s))
            && other == name
        {
            found.insert(m, dir.join(s));
        }
    }
    if found.len() < 2 {
        return vec![path.to_path_buf()];
    }
    // A gap: these aren't one film, or one is missing.
    if found.keys().enumerate().any(|(i, m)| *m as usize != i + 1) {
        return vec![path.to_path_buf()];
    }
    found.into_values().collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(|n| Path::new("/lib").join(n)).collect()
    }

    fn names(p: &[PathBuf]) -> Vec<String> {
        let mut v: Vec<String> = p.iter().map(|x| x.file_name().unwrap().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn stacking_keeps_the_first_part() {
        let all = paths(&[
            "A CD1.avi",
            "A CD2.avi",
            "A CD3.avi",
            "Solo CD1.avi",
            "B CD1.mkv",
            "B CD3.mkv",
            "C part1.mkv",
            "C part2.avi",
            "Other.mkv",
        ]);
        let kept = names(&drop_later_parts(&all));
        assert_eq!(
            kept,
            ["A CD1.avi", "B CD1.mkv", "B CD3.mkv", "C part1.mkv", "C part2.avi", "Other.mkv", "Solo CD1.avi"]
        );
        let stacks = find_stacks(&all);
        assert_eq!(stacks.len(), 1);
        assert_eq!(names(&stacks[0].parts), ["A CD1.avi", "A CD2.avi", "A CD3.avi"]);
    }

    #[test]
    fn stacked_parts_of_a_first_part() {
        let sibs: Vec<String> =
            ["A CD1.avi", "A CD2.avi", "A CD3.avi", "B CD1.mkv", "B CD3.mkv", "Other.mkv"].map(String::from).to_vec();
        let parts = stacked_parts(Path::new("/lib/A CD1.avi"), &sibs);
        assert_eq!(parts.len(), 3);
        assert!(parts[2].ends_with("A CD3.avi"));
        assert_eq!(stacked_parts(Path::new("/lib/A CD2.avi"), &sibs).len(), 1, "a later part is only itself");
        assert_eq!(stacked_parts(Path::new("/lib/B CD1.mkv"), &sibs).len(), 1, "a gap");
        assert_eq!(stacked_parts(Path::new("/lib/Other.mkv"), &sibs).len(), 1, "an ordinary file");
    }

    #[test]
    fn marker_forms() {
        assert_eq!(part_of("The Paper Lantern (2011) CD2"), Some(("the paper lantern (2011)".into(), 2)));
        assert_eq!(part_of("Film dvd 1").map(|p| p.1), Some(1));
        assert_eq!(part_of("Film disc2").map(|p| p.1), Some(2));
        assert_eq!(part_of("Film.pt2").map(|p| p.1), Some(2));
        assert_eq!(part_of("Film part2").map(|p| p.1), Some(2));
        assert_eq!(part_of("Film (2004) Part 3").map(|p| p.1), Some(3));
        assert_eq!(part_of("Film (2004) - pt 1").map(|p| p.1), Some(1));
        assert_eq!(part_of("Night Falls Part 2"), None, "a sequel, not a part");
        assert_eq!(part_of("Show S01E02 CD1"), None, "an episode is never in parts");
        assert_eq!(part_of("Show 1x02 part1"), None);
        assert_eq!(part_of("Film CD17"), None, "up to 16 parts");
        assert_eq!(part_of("Film CD0"), None);
        assert_eq!(part_of("CD1"), None, "no name left");
    }

    #[test]
    fn at_most_sixteen_parts() {
        let all: Vec<PathBuf> = (1..=16).map(|n| PathBuf::from(format!("/lib/Big CD{n}.mkv"))).collect();
        assert_eq!(find_stacks(&all)[0].parts.len(), 16);
        assert_eq!(drop_later_parts(&all).len(), 1);
    }
}
