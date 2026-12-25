// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading names: what a path says about a title, with no disk and no database. [`parse_path`] is
//! the one call a scan makes per file; the modules under it are the pieces, each usable alone.

pub mod creators;
pub mod discs;
pub mod endings;
pub mod episode;
pub mod extras;
pub mod ids;
pub mod kinds;
pub mod parts;
pub mod paths;
pub mod rules;
pub mod title;

pub use creators::{CreatorPath, creator_from_path, music_video_names};
pub use discs::{DiscFolder, disc_folder_name};
pub use episode::{EpisodeRef, parse_episode};
pub use extras::{ExtraName, ExtraType, extra_from_path};
pub use ids::{MatchRef, id_tag, strip_id_tags};
pub use kinds::{
    FileClass, KINDS, KindInfo, LibraryKind, ScanProfile, classify, is_converted_copy, is_mac_sidecar, is_sample,
    skip_dir,
};
pub use parts::{part_of, stacked_parts};
pub use paths::path_allowed;
pub use rules::{MatchRule, RuleResult, RuleSet};
pub use title::{parse_name, sort_title, told_apart};

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Why a scan leaves a file out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Skipped {
    /// A "._" companion file (LIB-018).
    MacSidecar,
    /// A converted copy of another file (LIB-019).
    ConvertedCopy,
    /// A folder on the way is one a scan never looks into (LIB-017).
    Folder,
    /// A sample (LIB-016): named "sample…" or, when the size is known, under 5 MB.
    Sample,
}

/// What a path says, as far as names go.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Parsed {
    /// Why a scan would leave the file out. The rest is still filled in.
    pub skipped: Option<Skipped>,
    /// The title: a film's, a video's, a commercial's whole name, an episode's own title (empty
    /// when the name has none; see `episode.show`), a music video's title.
    pub title: String,
    /// The year in the name (or in its folder's name).
    pub year: Option<i32>,
    /// The title for sorting: "The", "A", "An" dropped.
    pub sort_title: String,
    /// An id written in the path. It wins over a search.
    pub id: Option<MatchRef>,
    /// Show, season and episode numbers (shows and anime).
    pub episode: Option<EpisodeRef>,
    /// The part number and the film's name without the part marker (film split over files).
    pub part: Option<(String, u32)>,
    /// The file is an extra of a title, from its folder or name ending.
    pub extra: Option<ExtraName>,
    /// What the library's first fitting rule says.
    pub rule: Option<RuleResult>,
    /// The creator of a video in a creators library (an artist, for music videos).
    pub creator: Option<CreatorPath>,
    /// The path is a disc folder.
    pub disc: bool,
}

/// What `parse_path` needs besides the path.
#[derive(Debug, Clone, Default)]
pub struct ParseOptions<'a> {
    /// The library's naming rules.
    pub rules: Option<&'a RuleSet>,
    /// The file's size in bytes, when known, so a small file can be taken for a sample.
    pub size: Option<u64>,
    /// `path` is a disc folder (VIDEO_TS, BDMV or a folder holding one), not a file.
    pub disc: bool,
    /// Every folder of the library, for a creators library to find the creator under. Defaults
    /// to `library_root`.
    pub roots: &'a [PathBuf],
}

/// Reads everything a path says about a title. `library_root` is the library folder holding it.
pub fn parse_path(kind: LibraryKind, library_root: &Path, path: &Path) -> Parsed {
    parse_path_with(kind, library_root, path, &ParseOptions::default())
}

/// [`parse_path`] with the library's rules, the file's size and so on.
pub fn parse_path_with(kind: LibraryKind, library_root: &Path, path: &Path, opts: &ParseOptions<'_>) -> Parsed {
    let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let rel = path.strip_prefix(library_root).unwrap_or(path);
    let dirs: Vec<String> = rel
        .parent()
        .map(|p| p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    let mut out = Parsed { disc: opts.disc, ..Parsed::default() };

    out.skipped = if is_mac_sidecar(&file) {
        Some(Skipped::MacSidecar)
    } else if is_converted_copy(&file) {
        Some(Skipped::ConvertedCopy)
    } else if dirs.iter().any(|d| skip_dir(kind, d)) {
        Some(Skipped::Folder)
    } else if !opts.disc
        && classify(&file) == FileClass::Video
        && is_sample(
            kind,
            &dirs.iter().map(String::as_str).collect::<Vec<_>>(),
            &file,
            opts.size.unwrap_or(u64::MAX),
        )
    {
        Some(Skipped::Sample)
    } else {
        None
    };

    let stem = if opts.disc { disc_folder_name(path) } else { title::strip_ext(&file).to_string() };
    out.id = id_tag(&path.to_string_lossy());
    out.rule = opts.rules.and_then(|r| r.test(path));

    // A commercial for a film is often named a trailer. It is a clip like the others and belongs to no title.
    if kind == LibraryKind::Commercials {
        if let Some(rule) = &mut out.rule {
            rule.extra = None;
        }
    } else if kind.is_video() && !opts.disc {
        let dir_refs: Vec<&str> = dirs.iter().map(String::as_str).collect();
        out.extra = extra_from_path(&dir_refs, &file);
    }

    if kind.is_episodic() && !opts.disc {
        out.episode = parse_episode(library_root, path);
    }
    if let Some(ep) = &out.episode {
        out.title = ep.title.clone();
        out.year = ep.show_year;
    } else if kind.is_creator() {
        let roots = if opts.roots.is_empty() {
            std::slice::from_ref(&library_root.to_path_buf()).to_vec()
        } else {
            opts.roots.to_vec()
        };
        out.creator = creator_from_path(&roots, path);
        out.title = creators::clean_title(&stem);
        if kind == LibraryKind::Musicvideos
            && let Some((artist, name)) = music_video_names(&file)
        {
            out.title = name;
            if let Some(c) = out.creator.as_mut() {
                c.creator = artist;
            } else {
                out.creator = Some(CreatorPath { creator: artist, playlist: None, dir: library_root.to_path_buf() });
            }
        }
    } else {
        let commercials = kind == LibraryKind::Commercials;
        let (mut t, mut y) = title::item_name(commercials, &strip_id_tags(&stem));
        // The folder's name is often better than "VIDEO_TS" or "movie.mkv".
        if !commercials
            && !opts.disc
            && y.is_none()
            && let Some(parent) = path.parent().filter(|p| *p != library_root && !p.as_os_str().is_empty())
        {
            let pname = parent.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let (pt, py) = parse_name(&strip_id_tags(&pname));
            if py.is_some() {
                (t, y) = (pt, py);
            }
        }
        out.title = t;
        out.year = y;
        if kind.is_video() && !kind.is_episodic() && !opts.disc {
            out.part = part_of(&stem);
        }
    }
    if let Some(r) = &out.rule {
        if let Some(t) = &r.title {
            out.title = t.clone();
        }
        if r.year.is_some() {
            out.year = r.year;
        }
        if out.id.is_none() {
            out.id = r.id.clone();
        }
    }
    out.sort_title = sort_title(&out.title);
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn p(kind: LibraryKind, rel: &str) -> Parsed {
        let root = Path::new("/lib");
        parse_path(kind, root, &root.join(rel))
    }

    #[test]
    fn a_film_in_a_folder() {
        let r = p(LibraryKind::Movies, "The Paper Lantern (2011) [tmdbid-77]/The Paper Lantern (2011) [tmdbid-77].mkv");
        assert_eq!(
            (r.title.as_str(), r.year, r.sort_title.as_str()),
            ("The Paper Lantern", Some(2011), "Paper Lantern")
        );
        assert_eq!(r.id, Some(MatchRef { source: "tmdb".into(), id: "77".into() }));
        assert_eq!(r.skipped, None);
    }

    #[test]
    fn the_folder_gives_the_year_when_the_file_has_none() {
        let r = p(LibraryKind::Movies, "Quiet Pier (1987)/movie.mkv");
        assert_eq!((r.title.as_str(), r.year), ("Quiet Pier", Some(1987)));
        let top = p(LibraryKind::Movies, "movie.mkv");
        assert_eq!(top.year, None);
    }

    #[test]
    fn a_commercial_is_never_an_extra() {
        for name in ["Paper Lantern trailer.mp4", "Paper Lantern-teaser.mp4", "Trailers/Quiet Pier.mp4"] {
            assert_eq!(p(LibraryKind::Commercials, name).extra, None, "{name}");
        }
        assert_eq!(p(LibraryKind::Commercials, "Paper Lantern trailer.mp4").title, "Paper Lantern trailer");
    }

    #[test]
    fn split_films_and_extras() {
        let r = p(LibraryKind::Movies, "Film (2004)/Film (2004) CD2.avi");
        assert_eq!(r.part, Some(("film (2004)".into(), 2)));
        let e = p(LibraryKind::Movies, "Film (2004)/Trailers/teaser.mkv");
        assert_eq!(e.extra.map(|x| x.kind), Some(ExtraType::Trailer));
        let e = p(LibraryKind::Movies, "Film (2004)/Film (2004)-featurette.mkv");
        assert_eq!(e.extra.map(|x| x.kind), Some(ExtraType::Featurette));
    }

    #[test]
    fn episodes_in_show_libraries_only() {
        let r = p(LibraryKind::Shows, "Show (2002)/Season 2/Show - S02E15-E16 - Two Part.mkv");
        let ep = r.episode.unwrap();
        assert_eq!((ep.show.as_str(), ep.season, ep.episode, ep.episode_end), ("Show", 2, 15, Some(16)));
        assert_eq!(r.title, "Two Part");
        assert!(p(LibraryKind::Movies, "Show/Season 2/Show - S02E15.mkv").episode.is_none());
    }

    #[test]
    fn commercials_keep_the_whole_name() {
        let r = p(LibraryKind::Commercials, "2000 Hearthside 2000 Sale.mp4");
        assert_eq!((r.title.as_str(), r.year), ("2000 Hearthside 2000 Sale", Some(2000)));
    }

    #[test]
    fn what_a_scan_leaves_out() {
        assert_eq!(p(LibraryKind::Movies, "._Film.mkv").skipped, Some(Skipped::MacSidecar));
        assert_eq!(p(LibraryKind::Movies, "Film.wms-converted.mkv").skipped, Some(Skipped::ConvertedCopy));
        assert_eq!(p(LibraryKind::Movies, ".hidden/Film.mkv").skipped, Some(Skipped::Folder));
        assert_eq!(p(LibraryKind::Movies, "Sample-Film.mkv").skipped, Some(Skipped::Sample));
        let root = Path::new("/lib");
        let small = parse_path_with(
            LibraryKind::Movies,
            root,
            &root.join("Film.mkv"),
            &ParseOptions { size: Some(1000), ..ParseOptions::default() },
        );
        assert_eq!(small.skipped, Some(Skipped::Sample));
        let big = parse_path_with(
            LibraryKind::Movies,
            root,
            &root.join("Film.mkv"),
            &ParseOptions { size: Some(900 << 20), ..ParseOptions::default() },
        );
        assert_eq!(big.skipped, None);
        let clip = parse_path_with(
            LibraryKind::Videos,
            root,
            &root.join("Film.mkv"),
            &ParseOptions { size: Some(10), ..ParseOptions::default() },
        );
        assert_eq!(clip.skipped, None);
    }

    #[test]
    fn creators_and_music_videos() {
        let r = p(LibraryKind::Channels, "Maker/Series/A Day Out [abc123XYZ_-].mp4");
        assert_eq!(r.title, "A Day Out");
        let c = r.creator.unwrap();
        assert_eq!((c.creator.as_str(), c.playlist.as_deref()), ("Maker", Some("Series")));
        let m = p(LibraryKind::Musicvideos, "Folder/Harbour Band - Slow Tide.mp4");
        assert_eq!((m.title.as_str(), m.creator.unwrap().creator.as_str()), ("Slow Tide", "Harbour Band"));
    }

    #[test]
    fn a_rule_overrides_the_name() {
        let root = PathBuf::from("/lib");
        let rules = RuleSet::new(
            vec![root.clone()],
            vec![MatchRule {
                pattern: "Harbour Studio/{year} - {title}".into(),
                enabled: true,
                ..MatchRule::default()
            }],
        )
        .unwrap();
        let r = parse_path_with(
            LibraryKind::Movies,
            &root,
            &root.join("Harbour Studio/1987 - A Quiet Pier.mkv"),
            &ParseOptions { rules: Some(&rules), ..ParseOptions::default() },
        );
        assert_eq!((r.title.as_str(), r.year), ("A Quiet Pier", Some(1987)));
    }

    #[test]
    fn a_disc_folder_is_named_after_its_folder() {
        let root = Path::new("/lib");
        let r = parse_path_with(
            LibraryKind::Movies,
            root,
            &root.join("Film (1999)/VIDEO_TS"),
            &ParseOptions { disc: true, ..ParseOptions::default() },
        );
        assert_eq!((r.title.as_str(), r.year, r.disc), ("Film", Some(1999), true));
    }
}
