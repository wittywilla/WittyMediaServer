// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tidying a library of music: what looks like one thing written two ways, or a song that lost its album, is proposed
//! to an administrator, with why. Nothing changes until they accept it, and then it is a change like one made by hand
//! ([`crate::music_edit`]): scans keep it, undo takes it back, and no music file is written to.
//!
//! A false join is worse than a miss, so each rule asks for more than a likeness of names. Nothing is compared with
//! everything else: names are looked up by their plain form ([`wms_scan::music::alike`]), and songs are only read for
//! the few albums and folders where something was found.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use wms_scan::music::VARIOUS_ARTISTS;
use wms_scan::music::alike::{album_form, artist_form, differences, disc_in_title, without_guests};
use wms_scan::music::group::album_folder;

use crate::browse_music::{Sql, song_seen};
use crate::describe::history;
use crate::music_edit::{MusicKind, check, step};
use crate::scan::music::{UNKNOWN_ALBUM, UNKNOWN_ARTIST, artist_key, range};
use crate::{Error, Library, items, now};

/// The most proposals of one kind given at once. More come as these are decided.
const MOST: usize = 100;
/// The most songs of one folder that are looked at for ones that lost their album.
const MOST_IN_FOLDER: usize = 3000;
/// The most of what was left that is listed.
const MOST_LEFT: i64 = 500;

/// What a proposal is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TidyKind {
    /// Songs without an album, that belong to the album in their folder.
    Songs,
    /// One album in several parts.
    Album,
    /// One artist written in several ways.
    Artist,
    /// Albums under an artist "feat." someone, that are the artist's.
    Guests,
    /// An album under Various Artists whose songs are all by one.
    OneArtist,
}

impl TidyKind {
    /// Its word.
    pub fn word(self) -> &'static str {
        match self {
            TidyKind::Songs => "songs",
            TidyKind::Album => "album",
            TidyKind::Artist => "artist",
            TidyKind::Guests => "guests",
            TidyKind::OneArtist => "oneArtist",
        }
    }
}

/// A song, album or artist a proposal is about, as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TidyItem {
    /// Its number.
    pub id: i64,
    /// Which it is.
    pub kind: MusicKind,
    /// What it is called.
    pub title: String,
    /// Whose it is; an artist's own name.
    pub artist: String,
    /// How many of its songs the administrator sees; 1 for a song.
    pub songs: usize,
    /// A song's track number.
    pub track: Option<i64>,
}

/// Something that could be tidied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TidyProposal {
    /// Names it, the same after any scan.
    pub key: String,
    /// What it is about.
    pub kind: TidyKind,
    /// The name everything goes under: an artist, or an album.
    pub name: String,
    /// The names to choose between, the suggested one first.
    pub names: Vec<String>,
    /// The artist of the album; empty when it is about artists.
    pub artist: String,
    /// What it is about.
    pub items: Vec<TidyItem>,
    /// Why, as words: the differences of [`differences`], and `sameFolder`, `folderName`, `numbersFit`, `sameArtist`,
    /// `discs`, `sharedAlbum`, `guests` and `oneArtist`.
    pub reasons: Vec<&'static str>,
    /// The folder the songs are in, for songs without an album.
    pub folder: Option<String>,
    /// The discs that names of albums say they are.
    discs: HashMap<i64, i64>,
    /// The keys of its albums and artists, or for a song the album it is in, to tell that nothing changed since.
    then: Vec<String>,
}

/// Something left as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TidyLeft {
    /// The key of the proposal.
    pub key: String,
    /// What it was about.
    pub kind: String,
    /// The name it proposed.
    pub name: String,
    /// The artist of the album; empty when it was about artists.
    pub artist: String,
}

/// What there is to tidy in one library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MusicTidy {
    /// The proposals, by kind and then by name.
    pub proposals: Vec<TidyProposal>,
    /// There are more than these.
    pub more: bool,
    /// What was left as it is, the latest first.
    pub left: Vec<TidyLeft>,
}

struct Artist {
    id: i64,
    key: String,
    name: String,
    hidden: bool,
    /// Where its albums are in the list of them.
    albums: Vec<usize>,
}

struct Album {
    id: i64,
    /// Where its artist is in the list of them.
    artist: usize,
    key: String,
    title: String,
    year: Option<i64>,
    hidden: bool,
    /// One of its songs' files.
    file: Option<String>,
}

impl Album {
    fn unknown(&self) -> bool {
        self.key.ends_with('\n') || self.title.eq_ignore_ascii_case(UNKNOWN_ALBUM)
    }
}

#[derive(Clone)]
struct Tune {
    id: i64,
    album: i64,
    path: String,
    title: String,
    number: Option<i64>,
    disc: Option<i64>,
    artist: String,
    /// An administrator said which album it is on.
    by_hand: bool,
    seen: bool,
}

/// One part of an album: its songs, and the disc its name says it is.
struct Part<'a> {
    tunes: &'a [Tune],
    disc: Option<i64>,
}

fn known(name: &str) -> bool {
    !name.is_empty() && !name.eq_ignore_ascii_case(UNKNOWN_ARTIST) && !various(name)
}

fn various(name: &str) -> bool {
    name.eq_ignore_ascii_case(VARIOUS_ARTISTS) || name.eq_ignore_ascii_case("Various")
}

/// The plain form of who performs a song, without guests.
fn performer(name: &str) -> String {
    artist_form(without_guests(name).unwrap_or(name))
}

fn key_of(kind: TidyKind, about: &[&str]) -> String {
    let mut hash = Sha256::new();
    hash.update(kind.word());
    for part in about {
        hash.update([0]);
        hash.update(part);
    }
    hash.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// The folder a song's file is in, not the album's: "CD1" for a song in one.
fn own_folder(path: &str) -> String {
    let dir = Path::new(path).parent().and_then(Path::file_name);
    dir.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

struct Look<'c> {
    c: &'c Connection,
    viewer: &'c Viewer,
    library: i64,
    seen: Sql,
    artists: Vec<Artist>,
    albums: Vec<Album>,
    /// Where each album is in the list.
    at: HashMap<i64, usize>,
    /// Where each artist is, by key.
    keys: HashMap<String, usize>,
    left: HashSet<String>,
    out: Vec<TidyProposal>,
    more: bool,
}

impl<'c> Look<'c> {
    fn new(c: &'c Connection, viewer: &'c Viewer, library: i64) -> Result<Look<'c>, Error> {
        let kind: Option<String> =
            c.query_row("SELECT kind FROM libraries WHERE id = ?1", [library], |r| r.get(0)).optional()?;
        if kind.as_deref() != Some("music") || !viewer.limits.allows_library(library) {
            return Err(Error::NotFound);
        }
        let mut artists: Vec<Artist> = c
            .prepare_cached(
                "SELECT id, key, title, hidden FROM items
                 WHERE library_id = ?1 AND kind = 'artist' AND missing = 0 ORDER BY sort_title, id",
            )?
            .query_map([library], |r| {
                let hidden = r.get::<_, i64>(3)? != 0;
                Ok(Artist { id: r.get(0)?, key: r.get(1)?, name: r.get(2)?, hidden, albums: Vec::new() })
            })?
            .collect::<Result<_, _>>()?;
        let by_id: HashMap<i64, usize> = artists.iter().enumerate().map(|(n, a)| (a.id, n)).collect();
        let mut albums = Vec::new();
        let mut q = c.prepare_cached(
            "SELECT al.id, al.parent_id, al.key, al.title, al.year, al.hidden,
               (SELECT t.key FROM items t WHERE t.parent_id = al.id AND t.missing = 0 LIMIT 1)
             FROM items al WHERE al.library_id = ?1 AND al.kind = 'album' AND al.missing = 0 ORDER BY al.sort_title, al.id",
        )?;
        let rows = q.query_map([library], |r| {
            let parent: Option<i64> = r.get(1)?;
            let artist = parent.and_then(|p| by_id.get(&p)).copied();
            Ok(artist.map(|artist| (r.get(0), artist, r.get(2), r.get(3), r.get(4), r.get::<_, i64>(5), r.get(6))))
        })?;
        for row in rows {
            let Some((id, artist, key, title, year, hidden, file)) = row? else { continue };
            artists[artist].albums.push(albums.len());
            albums.push(Album {
                id: id?,
                artist,
                key: key?,
                title: title?,
                year: year?,
                hidden: hidden? != 0,
                file: file?,
            });
        }
        let left = c
            .prepare_cached("SELECT key FROM music_tidy_left WHERE library_id = ?1")?
            .query_map([library], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        let at = albums.iter().enumerate().map(|(n, a)| (a.id, n)).collect();
        let keys = artists.iter().enumerate().filter(|(_, a)| !a.hidden).map(|(n, a)| (a.key.clone(), n)).collect();
        let seen = song_seen(viewer);
        Ok(Look { c, viewer, library, seen, artists, albums, at, keys, left, out: Vec::new(), more: false })
    }

    /// Songs, by a rule with its own arguments. Those out of the administrator's sight are marked, not left out: they
    /// take up their numbers.
    fn tunes(&self, rule: &str, args: &[Value], most: usize) -> Result<Vec<Tune>, Error> {
        let sql = format!(
            "SELECT i.id, i.parent_id, i.key, i.title, i.number, i.disc_number, coalesce(i.artist, ''),
               EXISTS (SELECT 1 FROM json_each(i.locks) WHERE value IN ('album', 'albumArtist')), ({})
             FROM {} WHERE i.kind = 'track' AND i.missing = 0 AND {rule} LIMIT {most}",
            self.seen.text,
            items::FROM
        );
        let args = self.seen.args.iter().chain(args);
        Ok(self
            .c
            .prepare_cached(&sql)?
            .query_map(params_from_iter(args), |r| {
                Ok(Tune {
                    id: r.get(0)?,
                    album: r.get::<_, Option<i64>>(1)?.unwrap_or_default(),
                    path: r.get(2)?,
                    title: r.get(3)?,
                    number: r.get(4)?,
                    disc: r.get(5)?,
                    artist: r.get(6)?,
                    by_hand: r.get::<_, i64>(7)? != 0,
                    seen: r.get::<_, Option<i64>>(8)?.unwrap_or(0) != 0,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    fn tunes_of(&self, album: usize) -> Result<Vec<Tune>, Error> {
        self.tunes("i.parent_id = ?", &[Value::Integer(self.albums[album].id)], usize::MAX >> 1)
    }

    /// Whether the administrator may see an album, or an artist.
    fn sees(&self, kind: MusicKind, id: i64) -> Result<bool, Error> {
        match check(self.c, self.viewer, kind, &[id]) {
            Ok(_) => Ok(true),
            Err(Error::NotFound) => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn full(&mut self, kind: TidyKind) -> bool {
        let full = self.out.iter().filter(|p| p.kind == kind).count() >= MOST;
        self.more |= full;
        full
    }

    fn album_item(&self, album: usize, songs: usize) -> TidyItem {
        let a = &self.albums[album];
        TidyItem {
            id: a.id,
            kind: MusicKind::Album,
            title: a.title.clone(),
            artist: self.artists[a.artist].name.clone(),
            songs,
            track: None,
        }
    }

    // -------------------------------------------------------------------------------------------- artists

    /// One artist written in several ways.
    fn artists(&mut self) -> Result<(), Error> {
        let mut forms: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (n, a) in self.artists.iter().enumerate() {
            if !a.hidden && known(&a.name) {
                forms.entry(artist_form(&a.name)).or_default().push(n);
            }
        }
        for (form, group) in forms {
            if form.is_empty() || group.len() < 2 {
                continue;
            }
            let key = key_of(TidyKind::Artist, &[&form]);
            if self.left.contains(&key) {
                continue;
            }
            if self.full(TidyKind::Artist) {
                break;
            }
            let mut members = Vec::new();
            for n in group {
                if !self.sees(MusicKind::Artist, self.artists[n].id)? {
                    continue;
                }
                let (mut songs, mut titles) = (0, HashSet::new());
                for a in &self.artists[n].albums {
                    let here = self.tunes_of(*a)?.iter().filter(|t| t.seen).count();
                    songs += here;
                    if here > 0 && !self.albums[*a].unknown() {
                        titles.insert(album_form(&self.albums[*a].title));
                    }
                }
                members.push((n, songs, titles));
            }
            if members.len() < 2 {
                continue;
            }
            members.sort_by_key(|(n, songs, _)| (std::cmp::Reverse(*songs), self.artists[*n].id));
            // A short name, and above all one that differs in its "The", may be two artists: an album they both have
            // tells that they are one.
            let letters = form.chars().count();
            let first = (self.artists[members[0].0].name.clone(), members[0].2.clone());
            let (mut reasons, mut shared) = (BTreeSet::new(), false);
            members.retain(|(n, _, titles)| {
                let name = &self.artists[*n].name;
                if *name == first.0 {
                    return true;
                }
                let how = differences(&first.0, name);
                let both = titles.iter().any(|t| !t.is_empty() && first.1.contains(t));
                let sure = both || letters >= if how.contains(&"the") { 5 } else { 4 };
                if sure {
                    shared |= both;
                    reasons.extend(how);
                }
                sure
            });
            if members.len() < 2 {
                continue;
            }
            let names: Vec<String> = members.iter().map(|(n, ..)| self.artists[*n].name.clone()).collect();
            let mut reasons: Vec<&'static str> = reasons.into_iter().collect();
            if shared {
                reasons.push("sharedAlbum");
            }
            let items = members.iter().map(|(n, songs, _)| {
                let a = &self.artists[*n];
                let (title, artist) = (a.name.clone(), a.name.clone());
                TidyItem { id: a.id, kind: MusicKind::Artist, title, artist, songs: *songs, track: None }
            });
            let proposal = TidyProposal {
                key,
                kind: TidyKind::Artist,
                name: names[0].clone(),
                names,
                artist: String::new(),
                items: items.collect(),
                reasons,
                folder: None,
                discs: HashMap::new(),
                then: members.iter().map(|(n, ..)| self.artists[*n].key.clone()).collect(),
            };
            self.out.push(proposal);
        }
        Ok(())
    }

    /// Albums under an artist and their guests, when the artist is there without them.
    fn guests(&mut self) -> Result<(), Error> {
        let mut forms: HashMap<String, usize> = HashMap::new();
        for (n, a) in self.artists.iter().enumerate() {
            if !a.hidden && known(&a.name) && without_guests(&a.name).is_none() {
                forms.entry(artist_form(&a.name)).or_insert(n);
            }
        }
        for n in 0..self.artists.len() {
            let Some(host) = without_guests(&self.artists[n].name) else { continue };
            let to = self.keys.get(&artist_key(host)).or_else(|| forms.get(&artist_form(host))).copied();
            let Some(to) = to else { continue };
            let key = key_of(TidyKind::Guests, &[&self.artists[n].key]);
            if self.artists[n].hidden || self.left.contains(&key) {
                continue;
            }
            if self.full(TidyKind::Guests) {
                break;
            }
            if !self.sees(MusicKind::Artist, self.artists[to].id)? {
                continue;
            }
            let (mut albums, mut fit) = (Vec::new(), true);
            for a in self.artists[n].albums.clone() {
                let tunes = self.tunes_of(a)?;
                let songs = tunes.iter().filter(|t| t.seen).count();
                if songs == 0 || self.albums[a].hidden {
                    continue;
                }
                fit &= self.joins(to, a, &tunes)?;
                albums.push((a, songs));
            }
            if albums.is_empty() || !fit {
                continue;
            }
            let name = self.artists[to].name.clone();
            let proposal = TidyProposal {
                key,
                kind: TidyKind::Guests,
                name: name.clone(),
                names: vec![name],
                artist: String::new(),
                items: albums.iter().map(|(a, songs)| self.album_item(*a, *songs)).collect(),
                reasons: vec!["guests"],
                folder: None,
                discs: HashMap::new(),
                then: albums.iter().map(|(a, _)| self.albums[*a].key.clone()).collect(),
            };
            self.out.push(proposal);
        }
        Ok(())
    }

    /// Whether an album can go to an artist: they have none of that name, or the two together are one whole.
    fn joins(&self, artist: usize, album: usize, tunes: &[Tune]) -> Result<bool, Error> {
        let title = self.albums[album].title.to_lowercase();
        let there = self.artists[artist].albums.iter().find(|a| self.albums[**a].title.to_lowercase() == title);
        let Some(there) = there else { return Ok(true) };
        let other = self.tunes_of(*there)?;
        Ok(fits(&[Part { tunes, disc: None }, Part { tunes: &other, disc: None }]))
    }

    /// Albums under Various Artists whose songs are all by one artist, with or without guests.
    fn one_artist(&mut self) -> Result<(), Error> {
        let holders: Vec<usize> =
            (0..self.artists.len()).filter(|n| !self.artists[*n].hidden && various(&self.artists[*n].name)).collect();
        let albums: Vec<usize> = holders.iter().flat_map(|n| self.artists[*n].albums.iter().copied()).collect();
        for album in albums {
            let key = key_of(TidyKind::OneArtist, &[&self.albums[album].key]);
            if self.albums[album].hidden || self.albums[album].unknown() || self.left.contains(&key) {
                continue;
            }
            if self.full(TidyKind::OneArtist) {
                break;
            }
            let a = &self.albums[album];
            let tunes = self.tunes_of(album)?;
            let songs = tunes.iter().filter(|t| t.seen).count();
            let one = tunes.first().map(|t| performer(&t.artist)).unwrap_or_default();
            if songs < 3 || one.is_empty() || !tunes.iter().all(|t| known(&t.artist) && performer(&t.artist) == one) {
                continue;
            }
            // The name as most songs without guests have it.
            let mut spelled: BTreeMap<&str, usize> = BTreeMap::new();
            for t in tunes.iter().filter(|t| without_guests(&t.artist).is_none()) {
                *spelled.entry(&t.artist).or_default() += 1;
            }
            let Some((name, _)) = spelled.into_iter().max_by_key(|(_, n)| *n) else { continue };
            if let Some(there) = self.keys.get(&artist_key(name))
                && !self.joins(*there, album, &tunes)?
            {
                continue;
            }
            let proposal = TidyProposal {
                key,
                kind: TidyKind::OneArtist,
                name: name.to_owned(),
                names: vec![name.to_owned()],
                artist: self.artists[a.artist].name.clone(),
                items: vec![self.album_item(album, songs)],
                reasons: vec!["oneArtist"],
                folder: None,
                discs: HashMap::new(),
                then: vec![a.key.clone()],
            };
            self.out.push(proposal);
        }
        Ok(())
    }

    // -------------------------------------------------------------------------------------------- albums

    /// Albums of one artist that are parts of one: written in two ways, or a disc each.
    fn parts(&mut self) -> Result<(), Error> {
        for n in 0..self.artists.len() {
            if self.artists[n].hidden || self.artists[n].albums.len() < 2 {
                continue;
            }
            let mut forms: BTreeMap<String, Vec<(usize, Option<i64>)>> = BTreeMap::new();
            for a in &self.artists[n].albums {
                let album = &self.albums[*a];
                if album.hidden || album.unknown() {
                    continue;
                }
                let (base, disc) = match disc_in_title(&album.title) {
                    Some((base, disc)) => (base, Some(i64::from(disc))),
                    None => (album.title.as_str(), None),
                };
                forms.entry(album_form(base)).or_default().push((*a, disc));
            }
            for (form, group) in forms {
                if form.is_empty() || group.len() < 2 {
                    continue;
                }
                let key = key_of(TidyKind::Album, &[&self.artists[n].key, &form]);
                if self.left.contains(&key) {
                    continue;
                }
                if self.full(TidyKind::Album) {
                    return Ok(());
                }
                if let Some(p) = self.whole(n, key, &group)? {
                    self.out.push(p);
                }
            }
        }
        Ok(())
    }

    fn whole(&self, artist: usize, key: String, group: &[(usize, Option<i64>)]) -> Result<Option<TidyProposal>, Error> {
        let years: BTreeSet<i64> = group.iter().filter_map(|(a, _)| self.albums[*a].year).collect();
        if years.len() > 1 {
            return Ok(None);
        }
        let mut parts = Vec::new();
        for (a, disc) in group {
            let tunes = self.tunes_of(*a)?;
            let songs = tunes.iter().filter(|t| t.seen).count();
            // A part that isn't theirs to see isn't told of.
            if songs == 0 {
                return Ok(None);
            }
            parts.push((*a, *disc, tunes, songs));
        }
        let views: Vec<Part<'_>> = parts.iter().map(|(_, disc, tunes, _)| Part { tunes, disc: *disc }).collect();
        if !fits(&views) {
            return Ok(None);
        }
        let folders = |t: &[Tune]| t.iter().map(|t| album_folder(Path::new(&t.path))).collect::<HashSet<PathBuf>>();
        let first = folders(&parts[0].2);
        let together = parts[1..].iter().all(|(_, _, t, _)| !folders(t).is_disjoint(&first));
        let numbered = parts.iter().all(|(_, _, t, _)| t.iter().all(|t| t.number.is_some_and(|n| n > 0)));
        let discs = parts.iter().any(|(_, disc, ..)| disc.is_some());
        if !together && !numbered {
            return Ok(None);
        }

        parts.sort_by_key(|(a, disc, _, songs)| (disc.is_some(), std::cmp::Reverse(*songs), self.albums[*a].id));
        let bare = |a: usize| disc_in_title(&self.albums[a].title).map_or(self.albums[a].title.as_str(), |(b, _)| b);
        let (mut names, mut had) = (Vec::new(), HashSet::new());
        for (a, ..) in &parts {
            if had.insert(bare(*a).to_lowercase()) {
                names.push(bare(*a).to_owned());
            }
        }
        let mut reasons: Vec<&'static str> =
            names[1..].iter().flat_map(|n| differences(&names[0], n)).collect::<BTreeSet<_>>().into_iter().collect();
        if discs {
            reasons.push("discs");
        }
        if together {
            reasons.push("sameFolder");
        }
        if numbered {
            reasons.push("numbersFit");
        }
        // Discs are in order, whichever has the most songs.
        parts.sort_by_key(|(_, disc, ..)| *disc);
        Ok(Some(TidyProposal {
            key,
            kind: TidyKind::Album,
            name: names[0].clone(),
            names,
            artist: self.artists[artist].name.clone(),
            items: parts.iter().map(|(a, _, _, songs)| self.album_item(*a, *songs)).collect(),
            reasons,
            folder: None,
            discs: parts.iter().filter_map(|(a, disc, ..)| Some((self.albums[*a].id, (*disc)?))).collect(),
            then: parts.iter().map(|(a, ..)| self.albums[*a].key.clone()).collect(),
        }))
    }

    // -------------------------------------------------------------------------------------------- songs

    /// Songs without an album, or with only their folder's name for one, in the folder of an album they fit in.
    fn songs(&mut self) -> Result<(), Error> {
        let mut folders: BTreeMap<PathBuf, HashSet<usize>> = BTreeMap::new();
        for (n, album) in self.albums.iter().enumerate() {
            if album.unknown() {
                for t in self.tunes_of(n)? {
                    folders.entry(album_folder(Path::new(&t.path))).or_default().insert(n);
                }
            } else if let Some(file) = &album.file {
                folders.entry(album_folder(Path::new(file))).or_default().insert(n);
            }
        }
        for (folder, there) in folders {
            let named = |n: &usize| {
                let a = &self.albums[*n];
                a.unknown() || a.file.as_deref().is_some_and(|f| own_folder(f) == a.title)
            };
            // One song of each album was looked at, so an album across folders may not be known to be in this one: a
            // song without an album is always worth the look.
            let worth = there.iter().any(|n| self.albums[*n].unknown()) || (there.len() > 1 && there.iter().any(named));
            if !worth {
                continue;
            }
            if self.full(TidyKind::Songs) {
                break;
            }
            if let Some(p) = self.lost(&folder)? {
                self.out.push(p);
            }
        }
        Ok(())
    }

    fn lost(&self, folder: &Path) -> Result<Option<TidyProposal>, Error> {
        let (from, to) = range(folder);
        let args = [Value::Integer(self.library), Value::Text(from), Value::Text(to)];
        let mut here = self.tunes("i.library_id = ? AND i.key >= ? AND i.key < ?", &args, MOST_IN_FOLDER)?;
        if here.len() == MOST_IN_FOLDER {
            return Ok(None);
        }
        here.retain(|t| album_folder(Path::new(&t.path)) == folder);

        // The albums here, by whether only the folder's name is behind them.
        let (mut by_folder, mut by_name) = (BTreeMap::<usize, usize>::new(), BTreeMap::<usize, usize>::new());
        for t in &here {
            let Some(at) = self.at.get(&t.album).copied() else { return Ok(None) };
            let album = &self.albums[at];
            if album.unknown() {
                continue;
            }
            let list = if album.title == own_folder(&t.path) { &mut by_folder } else { &mut by_name };
            *list.entry(at).or_default() += 1;
        }
        let one = |list: &BTreeMap<usize, usize>| (list.len() == 1).then(|| list.iter().next().map(|(a, n)| (*a, *n)));
        let (album, songs) = match (by_name.len(), one(&by_name).flatten(), one(&by_folder).flatten()) {
            (1, Some(named), _) => named,
            (0, _, Some(folder)) => folder,
            _ => return Ok(None),
        };
        let target = &self.albums[album];
        if songs < 2 || target.hidden || self.artists[target.artist].hidden {
            return Ok(None);
        }
        let key = key_of(TidyKind::Songs, &[&folder.to_string_lossy(), &target.key]);
        if self.left.contains(&key) || !self.sees(MusicKind::Album, target.id)? {
            return Ok(None);
        }
        // Songs named after the folder only follow an album the folder is named after, and never the most of them.
        let form = album_form(&target.title);
        let told = form.chars().count() >= 3
            && folder.file_name().is_some_and(|n| album_form(&n.to_string_lossy()).contains(&form))
            && by_folder.values().sum::<usize>() < songs;

        let owner = &self.artists[target.artist].name;
        let on = self.tunes_of(album)?;
        let performers: HashSet<String> = on.iter().map(|t| performer(&t.artist)).collect();
        let theirs = |t: &Tune| {
            let form = performer(&t.artist);
            !known(&t.artist) || various(owner) || form == artist_form(owner) || performers.contains(&form)
        };
        let titles: HashSet<String> = on.iter().map(|t| album_form(&t.title)).collect();
        let mut taken: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
        for t in &on {
            taken.entry(t.disc.unwrap_or(1)).or_default().extend(t.number);
        }
        let mut lost: BTreeMap<(i64, i64), Vec<&Tune>> = BTreeMap::new();
        for t in here.iter().filter(|t| t.album != target.id) {
            let Some(number) = t.number.filter(|n| *n > 0) else { continue };
            lost.entry((t.disc.unwrap_or(1), number)).or_default().push(t);
        }
        let (mut found, mut by_dir) = (Vec::new(), false);
        for ((disc, number), tunes) in lost {
            // Two songs for one place: which of them it is can't be told.
            let ([t], Some(numbers)) = (tunes.as_slice(), taken.get_mut(&disc)) else { continue };
            let nameless = self.at.get(&t.album).is_some_and(|a| self.albums[*a].unknown());
            let last = numbers.last().copied().unwrap_or(0);
            let fits = last > 0 && number <= last + 1 && !numbers.contains(&number);
            let title = album_form(&t.title);
            let twice = !title.is_empty() && titles.contains(&title);
            if !t.seen || t.by_hand || !(nameless || told) || !fits || twice || !theirs(t) {
                continue;
            }
            by_dir |= !nameless;
            numbers.insert(number);
            found.push((*t).clone());
        }
        if found.is_empty() {
            return Ok(None);
        }
        let mut reasons = vec!["sameFolder", "numbersFit"];
        if by_dir {
            reasons.push("folderName");
        }
        if found.iter().all(|t| known(&t.artist)) && !various(owner) {
            reasons.push("sameArtist");
        }
        let items = found.iter().map(|t| TidyItem {
            id: t.id,
            kind: MusicKind::Song,
            title: t.title.clone(),
            artist: t.artist.clone(),
            songs: 1,
            track: t.number,
        });
        Ok(Some(TidyProposal {
            key,
            kind: TidyKind::Songs,
            name: target.title.clone(),
            names: vec![target.title.clone()],
            artist: owner.clone(),
            items: items.collect(),
            reasons,
            folder: Some(folder.to_string_lossy().into_owned()),
            discs: HashMap::new(),
            then: found.iter().map(|t| t.album.to_string()).collect(),
        }))
    }
}

/// Whether parts make one album: no two songs have the same place on it, and no song is in two of them. Two copies of
/// one album aren't parts of it.
fn fits(parts: &[Part<'_>]) -> bool {
    let (mut places, mut titles) = (HashMap::new(), HashMap::new());
    for (n, part) in parts.iter().enumerate() {
        for t in part.tunes {
            let disc = part.disc.or(t.disc).unwrap_or(1);
            if let Some(number) = t.number
                && *places.entry((disc, number)).or_insert(n) != n
            {
                return false;
            }
            // Two discs may each have an "Intro".
            let title = album_form(&t.title);
            if !title.is_empty() && *titles.entry((part.disc.is_some().then_some(disc), title)).or_insert(n) != n {
                return false;
            }
        }
    }
    true
}

fn find(c: &Connection, viewer: &Viewer, library: i64) -> Result<(Vec<TidyProposal>, bool), Error> {
    let mut look = Look::new(c, viewer, library)?;
    look.songs()?;
    look.parts()?;
    look.artists()?;
    look.guests()?;
    look.one_artist()?;
    Ok((look.out, look.more))
}

fn left(c: &Connection, viewer: &Viewer, library: i64) -> Result<Vec<TidyLeft>, Error> {
    let mut q = c.prepare_cached(
        "SELECT l.key, l.kind, l.name, l.artist, i.id, i.kind FROM music_tidy_left l JOIN items i ON i.id = l.item_id
         WHERE l.library_id = ?1 ORDER BY l.at DESC, l.name LIMIT ?2",
    )?;
    let rows = q.query_map(params![library, MOST_LEFT], |r| {
        let of = TidyLeft { key: r.get(0)?, kind: r.get(1)?, name: r.get(2)?, artist: r.get(3)? };
        Ok((of, r.get::<_, i64>(4)?, r.get::<_, String>(5)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (of, id, kind) = row?;
        let kind = match kind.as_str() {
            "artist" => MusicKind::Artist,
            "album" => MusicKind::Album,
            _ => MusicKind::Song,
        };
        // Names of what isn't theirs to see, or is gone, aren't told.
        if check(c, viewer, kind, &[id]).is_ok() {
            out.push(of);
        }
    }
    Ok(out)
}

fn gone() -> Error {
    Error::Conflict("The music has changed since. Look at the list again.".into())
}

type Step = ((MusicKind, Vec<i64>), Vec<(String, String)>);

/// The changes accepting a proposal makes, with everything under `name`.
fn steps(c: &Connection, p: &TidyProposal, name: &str) -> Result<Vec<Step>, Error> {
    let set = |field: &str, value: &str| (field.to_owned(), value.to_owned());
    let ids = || p.items.iter().map(|i| i.id);
    Ok(match p.kind {
        TidyKind::Songs => {
            vec![((MusicKind::Song, ids().collect()), vec![set("album", name), set("albumArtist", &p.artist)])]
        }
        TidyKind::Guests | TidyKind::OneArtist => {
            ids().map(|id| ((MusicKind::Album, vec![id]), vec![set("albumArtist", name)])).collect()
        }
        TidyKind::Artist => p
            .items
            .iter()
            .filter(|i| artist_key(&i.title) != artist_key(name))
            .map(|i| ((MusicKind::Artist, vec![i.id]), vec![set("title", name)]))
            .collect(),
        TidyKind::Album => {
            let mut out = Vec::new();
            for i in &p.items {
                if let Some(disc) = p.discs.get(&i.id) {
                    let songs: Vec<i64> = c
                        .prepare_cached(
                            "SELECT id FROM items WHERE parent_id = ?1 AND kind = 'track' AND disc_number IS NOT ?2",
                        )?
                        .query_map([i.id, *disc], |r| r.get(0))?
                        .collect::<Result<_, _>>()?;
                    if !songs.is_empty() {
                        out.push(((MusicKind::Song, songs), vec![set("disc", &disc.to_string())]));
                    }
                }
                if i.title.to_lowercase() != name.to_lowercase() {
                    out.push(((MusicKind::Album, vec![i.id]), vec![set("title", name)]));
                }
            }
            out
        }
    })
}

/// That everything a proposal is about is still as it was when it was made.
fn unchanged(c: &Connection, p: &TidyProposal) -> Result<bool, Error> {
    let mut q = c.prepare_cached(
        "SELECT CASE kind WHEN 'track' THEN CAST(parent_id AS TEXT) ELSE key END FROM items WHERE id = ?1 AND missing = 0",
    )?;
    for (item, then) in p.items.iter().zip(&p.then) {
        let now: Option<Option<String>> = q.query_row([item.id], |r| r.get(0)).optional()?;
        if now.flatten().as_ref() != Some(then) {
            return Ok(false);
        }
    }
    Ok(true)
}

impl Library {
    /// What could be tidied in a library of music, and what was left as it is.
    pub async fn music_tidy(&self, viewer: &Viewer, library: i64) -> Result<MusicTidy, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let (proposals, more) = find(c, &viewer, library)?;
                Ok(MusicTidy { proposals, more, left: left(c, &viewer, library)? })
            })
            .await
    }

    async fn proposed(&self, viewer: &Viewer, library: i64, key: &str) -> Result<TidyProposal, Error> {
        let (viewer, key) = (viewer.clone(), key.to_owned());
        self.db.read(move |c| find(c, &viewer, library)?.0.into_iter().find(|p| p.key == key).ok_or_else(gone)).await
    }

    /// Makes the change a proposal is for, under one of its names (the suggested one when none is said). Gives the name
    /// of the change, for [`Library::undo_batch`], and how many songs it reached.
    pub async fn accept_music_tidy(
        &self,
        viewer: &Viewer,
        library: i64,
        key: &str,
        name: Option<&str>,
    ) -> Result<(String, usize), Error> {
        let p = self.proposed(viewer, library, key).await?;
        let name = name.unwrap_or(&p.name).to_owned();
        if !p.names.contains(&name) {
            return Err(Error::invalid("name", "Choose one of the names."));
        }
        let account = viewer.account.id;
        let (batch, songs, touched) = self
            .db
            .write(move |tx| {
                if !unchanged(tx, &p)? {
                    return Err(gone());
                }
                let batch = history::new_batch();
                let (mut songs, mut touched) = (0, BTreeSet::new());
                for (what, set) in steps(tx, &p, &name)? {
                    // A song's disc is said before its album's name: it is one song.
                    let counts = !(p.kind == TidyKind::Album && what.0 == MusicKind::Song);
                    let (n, ids) = step(tx, library, what, set, account, (batch.clone(), "tidy"))?;
                    songs += if counts { n } else { 0 };
                    touched.extend(ids);
                }
                Ok::<_, Error>((batch, songs, touched.into_iter().collect::<Vec<i64>>()))
            })
            .await?;
        self.items_changed(library, &touched).await;
        Ok((batch, songs))
    }

    /// Leaves what a proposal is about as it is, and doesn't propose it again.
    pub async fn leave_music_tidy(&self, viewer: &Viewer, library: i64, key: &str) -> Result<(), Error> {
        let p = self.proposed(viewer, library, key).await?;
        self.db
            .write(move |tx| {
                tx.execute(
                    "INSERT OR IGNORE INTO music_tidy_left (library_id, key, kind, name, artist, item_id, at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![library, p.key, p.kind.word(), p.name, p.artist, p.items.first().map(|i| i.id), now()],
                )?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// Lets something that was left be proposed again.
    pub async fn unleave_music_tidy(&self, viewer: &Viewer, library: i64, key: &str) -> Result<(), Error> {
        let (viewer, key) = (viewer.clone(), key.to_owned());
        self.db
            .write(move |tx| {
                if !left(tx, &viewer, library)?.iter().any(|l| l.key == key) {
                    return Err(Error::NotFound);
                }
                tx.execute("DELETE FROM music_tidy_left WHERE library_id = ?1 AND key = ?2", params![library, key])?;
                Ok(())
            })
            .await
    }
}
