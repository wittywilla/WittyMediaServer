// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Extras (LIB-052, LIB-053): a trailer, featurette, behind-the-scenes film, deleted scene,
//! interview or short that goes with a title instead of being one. Read from a folder name
//! ("Trailers/", "Behind The Scenes/") or a file name suffix ("Film-trailer.mkv").
//!
//! The Go server had its extras attached by hand, or by a library rule. This adds the usual
//! media-centre naming too, so a tidy library needs no rule.

use super::title::{ext_of, fixed, strip_ext};
use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// The kinds of bonus feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExtraType {
    /// A trailer.
    Trailer,
    /// A featurette.
    Featurette,
    /// Behind the scenes.
    BehindTheScenes,
    /// A deleted scene.
    DeletedScene,
    /// An interview.
    Interview,
    /// A commentary.
    Commentary,
    /// A short film.
    Short,
    /// Pictures: stills, sketches, posters.
    Gallery,
    /// Any other bonus feature.
    Other,
}

impl ExtraType {
    /// Every kind, in the order the server lists them.
    pub const ALL: [ExtraType; 9] = [
        ExtraType::Trailer,
        ExtraType::Featurette,
        ExtraType::BehindTheScenes,
        ExtraType::DeletedScene,
        ExtraType::Interview,
        ExtraType::Commentary,
        ExtraType::Short,
        ExtraType::Gallery,
        ExtraType::Other,
    ];

    /// The name stored and sent: `trailer`, `featurette`, `behind-the-scenes`, `deleted-scene`,
    /// `interview`, `short` or `other`.
    pub fn as_str(self) -> &'static str {
        match self {
            ExtraType::Trailer => "trailer",
            ExtraType::Featurette => "featurette",
            ExtraType::BehindTheScenes => "behind-the-scenes",
            ExtraType::DeletedScene => "deleted-scene",
            ExtraType::Interview => "interview",
            ExtraType::Commentary => "commentary",
            ExtraType::Short => "short",
            ExtraType::Gallery => "gallery",
            ExtraType::Other => "other",
        }
    }

    /// Reads a name from [`ExtraType::as_str`].
    pub fn parse(s: &str) -> Option<ExtraType> {
        ExtraType::ALL.into_iter().find(|t| t.as_str() == s)
    }
}

// The folder names media centres use, with spaces, dashes or underscores between words.
static FOLDER: LazyLock<Regex> = LazyLock::new(|| {
    fixed(
        r"(?i)^(trailers?|featurettes?|behind[ ._-]*the[ ._-]*scenes?|deleted[ ._-]*scenes?|interviews?|commentaries|making[ ._-]*of|shorts?|extras?|bonus|other|scenes?|samples?)$",
    )
});
static SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    fixed(
        r"(?i)^(.*?)[ ._-]+(trailer|featurette|behind[ ._-]*the[ ._-]*scenes?|deleted[ ._-]*scenes?|interview|short|other|scene|sample)$",
    )
});

fn from_word(w: &str) -> Option<ExtraType> {
    let w: String = w.chars().filter(|c| c.is_ascii_alphabetic()).collect::<String>().to_ascii_lowercase();
    Some(match w.trim_end_matches('s') {
        "trailer" => ExtraType::Trailer,
        "featurette" => ExtraType::Featurette,
        "behindthescene" => ExtraType::BehindTheScenes,
        "deletedscene" => ExtraType::DeletedScene,
        "interview" => ExtraType::Interview,
        "commentarie" => ExtraType::Commentary,
        "makingof" => ExtraType::Featurette,
        "short" => ExtraType::Short,
        "extra" | "bonu" | "other" | "scene" | "sample" => ExtraType::Other,
        _ => return None,
    })
}

/// Reads the kind of an extra from a folder name: "Trailers", "Featurettes", "Behind The Scenes",
/// "Deleted Scenes", "Interviews", "Shorts", or "Extras"/"Bonus"/"Other" for the rest.
pub fn extra_from_folder(name: &str) -> Option<ExtraType> {
    FOLDER.captures(name.trim()).and_then(|m| m.get(1)).and_then(|g| from_word(g.as_str()))
}

/// Reads the kind of an extra from a file name's ending: "Film-trailer.mkv", "Film.featurette.mkv",
/// "Film (2001) - Behind The Scenes.mkv". Returns the kind and the name without the ending (the
/// title the extra belongs to). The file's extension is ignored.
pub fn extra_from_file_name(file: &str) -> Option<(ExtraType, String)> {
    let stem = if ext_of(file).len() <= 5 { strip_ext(file) } else { file };
    let m = SUFFIX.captures(stem)?;
    let owner = m.get(1)?.as_str();
    if owner.trim().is_empty() {
        return None;
    }
    Some((from_word(m.get(2)?.as_str())?, owner.to_string()))
}

/// Where an extra was read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtraName {
    /// What kind of extra.
    pub kind: ExtraType,
    /// A name the extra goes with when its file name said which ("Film" of "Film-trailer.mkv").
    pub owner_name: Option<String>,
    /// How many folders up from the file the extra folder was ("Film/Trailers/a.mkv" is 0).
    pub folder_depth: usize,
}

/// Reads an extra from a path relative to the library, folders and file name: a folder such as
/// "Trailers" anywhere above the file, else the file name's ending. `None` for an ordinary file.
pub fn extra_from_path(dirs: &[&str], file: &str) -> Option<ExtraName> {
    for (i, d) in dirs.iter().rev().enumerate() {
        if let Some(kind) = extra_from_folder(d) {
            return Some(ExtraName { kind, owner_name: None, folder_depth: i });
        }
    }
    extra_from_file_name(file).map(|(kind, owner)| ExtraName { kind, owner_name: Some(owner), folder_depth: 0 })
}

/// A rule that marks a file as an extra attaches it only when exactly one film in its folder
/// could be its parent (films not themselves extras, not already attached): the rule says what the
/// file is, not which film it belongs to. Gives that film, or `None` when there are none or
/// several.
pub fn sole_parent<T>(films_in_folder: &[T]) -> Option<&T> {
    match films_in_folder {
        [only] => Some(only),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn folder_names() {
        for (n, want) in [
            ("Trailers", ExtraType::Trailer),
            ("featurettes", ExtraType::Featurette),
            ("Behind The Scenes", ExtraType::BehindTheScenes),
            ("behind-the-scenes", ExtraType::BehindTheScenes),
            ("Deleted Scenes", ExtraType::DeletedScene),
            ("Interviews", ExtraType::Interview),
            ("Commentaries", ExtraType::Commentary),
            ("Making Of", ExtraType::Featurette),
            ("Shorts", ExtraType::Short),
            ("Extras", ExtraType::Other),
            ("Bonus", ExtraType::Other),
        ] {
            assert_eq!(extra_from_folder(n), Some(want), "{n}");
        }
        assert_eq!(extra_from_folder("The Short Road"), None);
    }

    #[test]
    fn file_name_endings() {
        assert_eq!(
            extra_from_file_name("The Paper Lantern (2011)-trailer.mkv"),
            Some((ExtraType::Trailer, "The Paper Lantern (2011)".into()))
        );
        assert_eq!(extra_from_file_name("Film.featurette.mp4").map(|x| x.0), Some(ExtraType::Featurette));
        assert_eq!(extra_from_file_name("Film - Behind The Scenes.mkv").map(|x| x.0), Some(ExtraType::BehindTheScenes));
        assert_eq!(extra_from_file_name("Film_deleted_scene.mkv").map(|x| x.0), Some(ExtraType::DeletedScene));
        assert_eq!(extra_from_file_name("Film interview.mkv").map(|x| x.0), Some(ExtraType::Interview));
        assert_eq!(extra_from_file_name("Film short.mkv").map(|x| x.0), Some(ExtraType::Short));
        assert_eq!(extra_from_file_name("Film.mkv"), None);
        assert_eq!(extra_from_file_name("trailer.mkv"), None, "no title for it to go with");
    }

    #[test]
    fn path_reading() {
        let e = extra_from_path(&["Film (2001)", "Trailers"], "teaser.mkv").unwrap();
        assert_eq!((e.kind, e.folder_depth, e.owner_name), (ExtraType::Trailer, 0, None));
        let e = extra_from_path(&["Film (2001)", "Featurettes", "More"], "a.mkv").unwrap();
        assert_eq!((e.kind, e.folder_depth), (ExtraType::Featurette, 1));
        assert!(extra_from_path(&["Film (2001)"], "Film (2001).mkv").is_none());
        assert_eq!(ExtraType::parse("deleted-scene"), Some(ExtraType::DeletedScene));
        assert_eq!(ExtraType::parse("nope"), None);
        assert_eq!(ExtraType::ALL.len(), 9);
    }

    #[test]
    fn rule_extras_attach_only_when_alone() {
        assert_eq!(sole_parent(&["film"]), Some(&"film"));
        assert_eq!(sole_parent::<&str>(&[]), None);
        assert_eq!(sole_parent(&["a", "b"]), None);
    }
}
