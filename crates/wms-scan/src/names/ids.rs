// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Ids written in a file or folder name (LIB-029): `[tmdbid-123]`, `{imdb-tt0000123}`, `(tvdb 456)`.
//! An id in a name wins over a search.

use super::title::fixed;
use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

static ID_TAG: LazyLock<Regex> = LazyLock::new(|| {
    fixed(
        r"(?i)[\[{(]\s*(tmdbid|tmdb|imdbid|imdb|tvdbid|tvdb|tvmazeid|tvmaze|anilistid|anilist)[-= :]\s*([a-z0-9]{1,16})\s*[\]})]",
    )
});
static IMDB: LazyLock<Regex> = LazyLock::new(|| fixed(r"^tt\d{5,10}$"));

/// An id from a source, as a name gave it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MatchRef {
    /// `tmdb`, `imdb`, `tvdb`, `tvmaze` or `anilist`.
    pub source: String,
    /// The id, lower case.
    pub id: String,
}

/// Whether `id` looks like an IMDb id (`tt` and 5 to 10 digits).
pub fn is_imdb_id(id: &str) -> bool {
    IMDB.is_match(id)
}

/// Reads the first id out of a name (or a whole path). An IMDb id must look like one.
pub fn id_tag(name: &str) -> Option<MatchRef> {
    let m = ID_TAG.captures(name)?;
    let source = m.get(1)?.as_str().to_ascii_lowercase();
    let source = source.strip_suffix("id").unwrap_or(&source).to_string();
    let id = m.get(2)?.as_str().to_ascii_lowercase();
    if source == "imdb" && !is_imdb_id(&id) {
        return None;
    }
    Some(MatchRef { source, id })
}

/// The name without any id tags, so an id doesn't end up in a title.
pub fn strip_id_tags(name: &str) -> String {
    ID_TAG.replace_all(name, "").trim().to_string()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn id_tags_in_every_form() {
        let r = |s: &str, i: &str| MatchRef { source: s.into(), id: i.into() };
        for (name, want) in [
            ("A Film (2001) [tmdbid-123]", r("tmdb", "123")),
            ("A Film {imdb-tt0000123}", r("imdb", "tt0000123")),
            ("Show [tvdb-456]", r("tvdb", "456")),
            ("Show (tvmaze 7)", r("tvmaze", "7")),
            ("Anime [anilistid=99]", r("anilist", "99")),
            ("Film [IMDBID-TT0000123]", r("imdb", "tt0000123")),
            ("Show [tvmazeid-8]", r("tvmaze", "8")),
        ] {
            assert_eq!(id_tag(name), Some(want.clone()), "{name}");
            assert!(!strip_id_tags(name).contains(&want.id), "{name} kept its id: {}", strip_id_tags(name));
        }
        assert_eq!(id_tag("A Film [imdb-notanid]"), None, "that isn't an IMDb id");
        assert_eq!(id_tag("Plain Name"), None);
    }
}
