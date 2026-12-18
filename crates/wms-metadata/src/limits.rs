// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What each source may do on the network: how much of an answer is read, and whether a redirect is followed.
//!
//! This is the one place to look. A source that is not listed here gets [`DEFAULT`]. Every limit is
//! applied by [`crate::fetch::Request::limits`] and enforced by [`crate::http::HttpFetch`].
//!
//! Redirects are off unless a source needs them. Where they are on, at most [`MAX_REDIRECTS`] are followed and only to
//! `https` addresses; anything else is refused.

/// The most redirects followed, where they are followed at all.
pub const MAX_REDIRECTS: u32 = 5;

/// What one source may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The most bytes of answer that are read; more is an error.
    pub max_bytes: usize,
    /// Whether redirects are followed (to `https` only, at most [`MAX_REDIRECTS`]).
    pub follow_redirects: bool,
}

const MIB: usize = 1 << 20;

/// For a request that names no source: a few MiB of text, no redirects.
pub const DEFAULT: Limits = Limits { max_bytes: 4 * MIB, follow_redirects: false };
/// TMDB answers: JSON, no redirects.
pub const TMDB: Limits = Limits { max_bytes: 4 * MIB, follow_redirects: false };
/// TheTVDB answers (login and series data): JSON, no redirects. Episode lists of long shows can be large.
pub const TVDB: Limits = Limits { max_bytes: 8 * MIB, follow_redirects: false };
/// TVmaze answers: JSON, no redirects. Episode lists of long shows can be large.
pub const TVMAZE: Limits = Limits { max_bytes: 8 * MIB, follow_redirects: false };
/// AniList answers: JSON, no redirects.
pub const ANILIST: Limits = Limits { max_bytes: 4 * MIB, follow_redirects: false };
/// Wikidata answers: JSON, no redirects.
pub const WIKIDATA: Limits = Limits { max_bytes: 8 * MIB, follow_redirects: false };
/// A custom agent, the owner's own service: a small JSON answer, no redirects.
pub const AGENT: Limits = Limits { max_bytes: 2 * MIB, follow_redirects: false };
/// A studio or network picture from Wikimedia's servers: bigger, and its address may redirect.
pub const PICTURE: Limits = Limits { max_bytes: crate::logos::MAX_LOGO_BYTES, follow_redirects: true };

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_follow_redirects_and_every_cap_is_set() {
        let followers: Vec<bool> = [DEFAULT, TMDB, TVDB, TVMAZE, ANILIST, WIKIDATA, AGENT, PICTURE]
            .iter()
            .map(|l| l.follow_redirects)
            .collect();
        assert_eq!(followers, [false, false, false, false, false, false, false, true]);
        for l in [DEFAULT, TMDB, TVDB, TVMAZE, ANILIST, WIKIDATA, AGENT, PICTURE] {
            assert!(l.max_bytes > 0 && l.max_bytes <= 8 * MIB);
        }
    }
}
