// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Albums and artists are not stored apart: they are the songs grouped by album artist and album, so they can never
//! disagree with the files (LIB-074). One folder's songs naming the same album are one album (LIB-077), a compilation
//! with no one artist is under "Various Artists" (LIB-078), artists differing only in case are one (LIB-079), and an
//! audiobook's album is the book, its album artist the author, its tracks the chapters (LIB-081).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::tags::disc_in_folder_name;

/// The album artist of an album whose songs are by different artists and whose folder does not say whose it is.
pub const VARIOUS_ARTISTS: &str = "Various Artists";

/// A song as grouping sees it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Track {
    /// The library's id for the song.
    pub id: i64,
    /// Its file.
    pub path: PathBuf,
    /// Title.
    pub title: String,
    /// Artist.
    pub artist: String,
    /// Album artist ("" when none: the artist stands in).
    pub album_artist: String,
    /// Album ("" for none).
    pub album: String,
    /// Track number.
    pub track: Option<u32>,
    /// Disc number.
    pub disc: Option<u32>,
    /// Year.
    pub year: Option<i32>,
    /// Genre.
    pub genre: Option<String>,
    /// Length in seconds.
    pub duration_secs: f64,
}

impl Track {
    /// Who the song's album belongs to: the album artist, else the artist.
    pub fn owner(&self) -> &str {
        if self.album_artist.is_empty() { &self.artist } else { &self.album_artist }
    }
}

/// An album: songs grouped by album artist and album, without regard to case.
#[derive(Debug, Clone, PartialEq)]
pub struct Album {
    /// Album artist, as the first song spells it.
    pub artist: String,
    /// Title, as the first song spells it.
    pub title: String,
    /// The earliest year.
    pub year: Option<i32>,
    /// The songs' ids, by disc then track number then id: for an audiobook, the chapters in order.
    pub tracks: Vec<i64>,
    /// Total length.
    pub duration_secs: f64,
    /// The first song (what Play starts with).
    pub first: i64,
    /// The first genre found.
    pub genre: Option<String>,
}

/// An album artist (or an audiobook's author).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistGroup {
    /// Name, as the first song spells it.
    pub name: String,
    /// Distinct albums.
    pub albums: usize,
    /// Songs.
    pub tracks: usize,
}

/// Compares names without regard to case (Unicode lower-casing).
pub fn name_key(s: &str) -> String {
    s.to_lowercase()
}

fn order_key(t: &Track) -> (u32, u32, i64) {
    (t.disc.unwrap_or(1), t.track.unwrap_or(999_999), t.id)
}

/// The albums of a set of songs, by title (case-insensitive). Songs with no album at all are in the album "".
pub fn group_albums(tracks: &[Track]) -> Vec<Album> {
    let mut index: HashMap<(String, String), usize> = HashMap::new();
    let mut groups: Vec<(Album, Vec<&Track>)> = Vec::new();
    for t in tracks {
        let key = (name_key(t.owner()), name_key(&t.album));
        let i = *index.entry(key).or_insert_with(|| {
            groups.push((
                Album {
                    artist: t.owner().to_owned(),
                    title: t.album.clone(),
                    year: None,
                    tracks: Vec::new(),
                    duration_secs: 0.0,
                    first: t.id,
                    genre: None,
                },
                Vec::new(),
            ));
            groups.len() - 1
        });
        groups[i].1.push(t);
    }
    let mut out: Vec<Album> = groups
        .into_iter()
        .map(|(mut a, mut ts)| {
            ts.sort_by_key(|t| order_key(t));
            a.tracks = ts.iter().map(|t| t.id).collect();
            a.first = a.tracks.first().copied().unwrap_or(a.first);
            a.year = ts.iter().filter_map(|t| t.year).min();
            a.duration_secs = ts.iter().map(|t| t.duration_secs).sum();
            a.genre = ts.iter().find_map(|t| t.genre.clone());
            a
        })
        .collect();
    out.sort_by_key(|a| name_key(&a.title));
    out
}

/// The audiobooks of a set of tracks: the same grouping, the book being the album and its chapters the tracks in order.
pub fn group_books(tracks: &[Track]) -> Vec<Album> {
    group_albums(tracks)
}

/// The album artists of a set of songs, by name.
pub fn group_artists(tracks: &[Track]) -> Vec<ArtistGroup> {
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<(ArtistGroup, std::collections::HashSet<String>)> = Vec::new();
    for t in tracks {
        let i = *index.entry(name_key(t.owner())).or_insert_with(|| {
            out.push((ArtistGroup { name: t.owner().to_owned(), albums: 0, tracks: 0 }, Default::default()));
            out.len() - 1
        });
        out[i].0.tracks += 1;
        out[i].1.insert(name_key(&t.album));
    }
    let mut v: Vec<ArtistGroup> = out
        .into_iter()
        .map(|(mut a, albums)| {
            a.albums = albums.len();
            a
        })
        .collect();
    v.sort_by_key(|a| name_key(&a.name));
    v
}

/// The folder an album is in: a disc's folder ("CD1", "Disc 2") counts as its album's.
pub fn album_folder(path: &Path) -> PathBuf {
    let dir = path.parent().unwrap_or(Path::new(""));
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if disc_in_folder_name(&name).is_some() { dir.parent().unwrap_or(dir).to_owned() } else { dir.to_owned() }
}

/// An album title as people tell titles apart: not by case or spacing.
pub fn loose_album_name(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// The name most songs use; of names used as often, the first in order.
fn most_used(counts: &HashMap<String, usize>) -> String {
    let mut names: Vec<&String> = counts.keys().collect();
    names.sort();
    let mut best = names[0];
    for n in &names[1..] {
        if counts[*n] > counts[best] {
            best = n;
        }
    }
    best.clone()
}

/// The album artist of a folder whose songs are by different artists: the artist the folder above the album is named
/// after, when one of the songs is theirs (Music/An Artist/An Album), else Various Artists.
pub fn folder_artist(album_dir: &Path, artists: &[&str]) -> String {
    let parent =
        album_dir.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    artists
        .iter()
        .find(|a| !a.is_empty() && a.to_lowercase() == parent)
        .map_or_else(|| VARIOUS_ARTISTS.to_owned(), |a| (*a).to_owned())
}

/// Makes the songs of one album folder that name the same album one album. Two things split one folder's album:
/// a compilation's songs have their own artists and no album artist, so each song's artist stood in for it (the album
/// is then by the artist the folders name, when that is one of the songs' artists, else by Various Artists; each song
/// keeps its own artist); and album tags that differ in case or spacing (the spelling most songs use wins). Only
/// songs with an album are looked at. Nothing is written to the files; run it after reading the tags, as often as
/// wanted: a second run changes nothing. Returns how many songs changed.
pub fn unify_folder_albums(tracks: &mut [Track]) -> usize {
    let mut groups: HashMap<(PathBuf, String), Vec<usize>> = HashMap::new();
    let mut order = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        if t.album.is_empty() {
            continue;
        }
        let key = (album_folder(&t.path), loose_album_name(&t.album));
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(i);
    }
    let mut changed = 0;
    for key in order {
        let g = &groups[&key];
        if g.len() < 2 {
            continue;
        }
        let mut titles: HashMap<String, usize> = HashMap::new();
        let mut owners: HashMap<String, ()> = HashMap::new();
        for &i in g {
            *titles.entry(tracks[i].album.clone()).or_default() += 1;
            owners.insert(name_key(&tracks[i].album_artist), ());
        }
        let album = most_used(&titles);
        let several = owners.len() > 1;
        let owner = if several {
            let artists: Vec<&str> = g.iter().map(|&i| tracks[i].artist.as_str()).collect();
            folder_artist(&key.0, &artists)
        } else {
            tracks[g[0]].album_artist.clone()
        };
        for &i in g {
            let t = &mut tracks[i];
            if t.album == album && (t.album_artist == owner || !several) {
                continue;
            }
            t.album = album.clone();
            if several {
                t.album_artist = owner.clone();
            }
            changed += 1;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: i64, dir: &str, artist: &str, album_artist: &str, album: &str) -> Track {
        Track {
            id,
            path: PathBuf::from(format!("/music/{dir}/{id}.flac")),
            title: id.to_string(),
            artist: artist.into(),
            album_artist: album_artist.into(),
            album: album.into(),
            ..Track::default()
        }
    }

    #[test]
    fn artists_differing_only_in_case_are_one() {
        let tracks = vec![
            song(1, "The Debut", "Ada Lowe", "Ada Lowe", "The Debut"),
            song(2, "Second", "ada lowe", "ada lowe", "Second"),
            song(3, "Second", "ada lowe", "ada lowe", "SECOND"),
            song(4, "Other", "Bram Reyes", "Bram Reyes", "Other"),
        ];
        let artists = group_artists(&tracks);
        assert_eq!(artists.len(), 2, "{artists:?}");
        let ada = artists.iter().find(|a| a.name != "Bram Reyes").expect("ada");
        assert_eq!((ada.albums, ada.tracks), (2, 3));
        let albums = group_albums(&tracks);
        assert_eq!(albums.len(), 3, "{albums:?}");
        assert!(albums.iter().any(|a| a.tracks.len() == 2));
    }

    #[test]
    fn one_folder_is_one_album() {
        let mut t = vec![
            // No album artist in the tags: the scan used each song's artist.
            song(1, "Mono/The Animal Economy", "Mono", "Mono", "The Animal Economy"),
            song(2, "Mono/The Animal Economy", "Teague Cullen", "Teague Cullen", "The Animal Economy"),
            song(3, "Mono/The Animal Economy", "Winterstand", "Winterstand", "The Animal Economy"),
            // A compilation in a folder named after no one of its artists.
            song(4, "Compilations/Summer Hits", "A", "A", "Summer Hits"),
            song(5, "Compilations/Summer Hits", "B", "B", "Summer Hits"),
            // Spacing.
            song(6, "monophonic/2.5 beats", "monophonic", "monophonic", "2.5 beats"),
            song(7, "monophonic/2.5 beats", "monophonic", "monophonic", "2.5 beats"),
            song(8, "monophonic/2.5 beats", "monophonic", "monophonic", "2.5beats"),
            // Two discs in their own folders are one album.
            song(9, "Band/Long/CD1", "Band", "Band", "Long"),
            song(10, "Band/Long/CD2", "Band", "Band", "long"),
            // Two albums of the same name in different folders stay two.
            song(11, "X/Greatest Hits", "X", "X", "Greatest Hits"),
            song(12, "Y/Greatest Hits", "Y", "Y", "Greatest Hits"),
        ];
        unify_folder_albums(&mut t);
        let got: HashMap<String, usize> =
            group_albums(&t).iter().map(|a| (format!("{} / {}", a.artist, a.title), a.tracks.len())).collect();
        let want: HashMap<String, usize> = [
            ("Mono / The Animal Economy", 3),
            ("Various Artists / Summer Hits", 2),
            ("monophonic / 2.5 beats", 3),
            ("Band / Long", 2),
            ("X / Greatest Hits", 1),
            ("Y / Greatest Hits", 1),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        assert_eq!(got, want);
        assert_eq!(t[1].artist, "Teague Cullen", "each song keeps its own artist");
        assert_eq!(unify_folder_albums(&mut t), 0, "a second run changes nothing");
    }

    #[test]
    fn a_book_is_its_chapters_in_order() {
        let mk = |id, track| Track {
            id,
            track: Some(track),
            ..song(id, "An Author/The Long Road", "An Author", "An Author", "The Long Road")
        };
        let books = group_books(&[mk(1, 3), mk(2, 1), mk(3, 2)]);
        assert_eq!(books.len(), 1);
        assert_eq!(
            (books[0].artist.as_str(), books[0].tracks.clone(), books[0].first),
            ("An Author", vec![2, 3, 1], 2)
        );
    }

    #[test]
    fn discs_sort_before_tracks() {
        let mk = |id, disc, track| Track { id, disc: Some(disc), track: Some(track), ..song(id, "A/B", "A", "A", "B") };
        assert_eq!(group_albums(&[mk(1, 2, 1), mk(2, 1, 2), mk(3, 1, 1)])[0].tracks, vec![3, 2, 1]);
    }
}
