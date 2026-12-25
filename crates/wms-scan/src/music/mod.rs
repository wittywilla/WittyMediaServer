// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Music: tags (probe or native reader, names filling the gaps), album covers, grouping into albums, artists and
//! audiobooks, playlist files, stems and canvases, and matching songs with music videos.

pub mod alike;
pub mod cover;
pub mod extras;
pub mod group;
pub mod matching;
pub mod native;
pub mod playlist;
pub mod tags;

pub use cover::{CoverCandidate, album_cover, is_loose_cover_name, is_usual_cover_name, pick_cover, picture_is_whole};
pub use extras::{
    Found, FoundKind, MAX_CANVAS_SIDECAR, Owner, Stem, canvas_candidates, canvas_mime, canvas_owner, drop_title_extras,
    find_stems, stem_name, stem_owners,
};
pub use group::{
    Album, ArtistGroup, Track, VARIOUS_ARTISTS, group_albums, group_artists, group_books, unify_folder_albums,
};
pub use matching::{Pair, Recording, match_videos};
pub use native::{NativeTags, Picture, embedded_picture, embedded_picture_file, read_tags, read_tags_file};
pub use playlist::{ResolvedPlaylist, parse_entries, playlist_format, playlist_target, resolve_playlist};
pub use tags::{Advisory, TrackTags, advisory_age, advisory_tag, resolve_tags, tags_from_info, tags_from_map};
