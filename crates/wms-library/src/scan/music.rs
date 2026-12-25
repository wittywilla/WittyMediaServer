// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Scanning music, audiobooks and podcasts: tracks are the files, and albums and artists are made of them, grouped by
//! album artist and album so they can never disagree with the files (LIB-074 to LIB-081, LIB-105).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::json;
use wms_db::rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use wms_media::MediaInfo;
use wms_scan::music::group::album_folder;
use wms_scan::music::tags::{fill_from_names, tags_from_info, tags_from_map};
use wms_scan::music::{
    Track, TrackTags, VARIOUS_ARTISTS, album_cover, parse_entries, playlist_format, playlist_target, read_tags_file,
    resolve_playlist, stem_owners, unify_folder_albums,
};
use wms_scan::names::LibraryKind;
use wms_scan::names::kinds::FileClass;
use wms_scan::walk::WalkItem;

use super::disc::{DiscKind, image_kind};
use super::index::{Cand, Job};
use super::job::{R, Runner};
use super::sound::{apply_midi, read_midi, read_tune};
use super::store::{self, Draft, Pic, Run};
use crate::Error;

pub(crate) const UNKNOWN_ARTIST: &str = "Unknown Artist";
pub(crate) const UNKNOWN_ALBUM: &str = "Unknown Album";

/// The key an artist is kept under: names that differ only in capitals, spacing or the shape of an apostrophe or dash
/// are one artist (LIB-079).
pub(crate) fn artist_key(name: &str) -> String {
    let plain: String = name
        .chars()
        .filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{feff}' | '\0'))
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' | '\u{02bc}' => '\'',
            '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
            c => c,
        })
        .collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

pub(crate) fn album_key(owner: &str, album: &str) -> String {
    format!("{}\n{}", owner.to_lowercase(), album.to_lowercase())
}

/// The artist and album a track goes under.
pub(crate) fn containers(
    kind: LibraryKind,
    t: &TrackTags,
    pic: Option<Pic>,
    dir_cover: Option<PathBuf>,
) -> (Draft, Draft) {
    let owner = if !t.album_artist.is_empty() {
        t.album_artist.clone()
    } else if !t.artist.is_empty() {
        t.artist.clone()
    } else {
        UNKNOWN_ARTIST.to_owned()
    };
    let album_title = if t.album.is_empty() { UNKNOWN_ALBUM.to_owned() } else { t.album.clone() };
    let mut artist = Draft::new("artist", artist_key(&owner), owner.clone());
    artist.describe = true;
    let mut album = Draft::new("album", album_key(&owner, &t.album), album_title);
    album.parent = None;
    album.year = t.year.map(i64::from);
    album.artist = Some(owner.clone());
    album.album_artist = Some(owner);
    album.describe = true;
    if kind == LibraryKind::Audiobooks {
        album.extra.insert("book".into(), json!(true)); // the album is the book, its artist the author (LIB-081)
    }
    if kind == LibraryKind::Podcasts {
        album.extra.insert("podcast".into(), json!(true));
    }
    let cover =
        dir_cover.map(|p| Pic { role: "cover", source: "beside", location: p.to_string_lossy().into_owned() }).or(pic);
    // A song with no picture says nothing of the album's: it doesn't take away the one another song gave it.
    album.pictures = cover.map(|c| vec![c]);
    (artist, album)
}

fn sort_name(s: &str) -> String {
    wms_scan::names::sort_title(s)
}

/// The tags of one song, from the probe and the names, or from the native reader when there is no probe (LIB-075).
fn tags_of(info: Option<&MediaInfo>, native: Option<&BTreeMapTags>, path: &Path, roots: &[PathBuf]) -> TrackTags {
    let base = match (info, native) {
        (Some(i), _) => tags_from_info(i, path),
        (None, Some(n)) => tags_from_map(n, path),
        (None, None) => TrackTags::default(),
    };
    fill_from_names(base, path, roots)
}

type BTreeMapTags = std::collections::BTreeMap<String, String>;

/// One folder of sound.
pub(crate) async fn group(r: &mut Runner, dir: &Path, items: Vec<WalkItem>) -> R<()> {
    // Playlist files are noted now and read once the songs they name are in.
    let mut songs = Vec::new();
    let mut playlists = Vec::new();
    for item in items {
        match &item {
            WalkItem::File(f)
                if f.class == FileClass::Other && playlist_format(&f.path.to_string_lossy()).is_some() =>
            {
                playlists.push(f.clone());
            }
            _ => songs.push(item),
        }
    }
    if !playlists.is_empty() {
        let (library, token) = (r.library, r.run.token);
        Box::pin(r.write(move |tx| {
            for p in playlists {
                let name = p.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let format = playlist_format(&p.path.to_string_lossy()).unwrap_or("m3u");
                tx.execute(
                    "INSERT INTO playlist_files (library_id, path, name, format, modified, seen) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT (library_id, path) DO UPDATE SET name = excluded.name, format = excluded.format,
                       modified = excluded.modified, seen = excluded.seen, missing = 0",
                    params![library, p.path.to_string_lossy(), name, format, p.stamp.mtime_ns, token],
                )?;
            }
            Ok::<_, Error>(())
        }))
        .await?;
    }
    let cands = super::disc::without_sheet_tracks(Box::pin(r.candidates(songs)).await?);
    let mut cands: Vec<Cand> = cands
        .into_iter()
        .filter(|c| !c.name().starts_with("._") && (c.class == FileClass::Audio || c.folder.is_none()))
        .collect();
    // Stems and canvases go with a song and aren't songs (LIB-105): left out when the song they belong to is there.
    let stems: HashSet<String> =
        cands.iter().filter_map(|c| c.path.file_stem().map(|s| s.to_string_lossy().to_lowercase())).collect();
    let mut drop = Vec::new();
    for (i, c) in cands.iter().enumerate() {
        if c.class != FileClass::Audio {
            continue;
        }
        let own = c.path.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        for o in stem_owners(&c.path) {
            if o.base == own && o.dir == c.path.parent().unwrap_or(Path::new("")) {
                continue;
            }
            let same_dir = o.dir == dir && stems.contains(&o.base);
            let elsewhere = !same_dir && owner_song_exists(r, &o.dir, &o.base).await?;
            if same_dir || elsewhere {
                drop.push(i);
                break;
            }
        }
    }
    for i in drop.into_iter().rev() {
        cands.remove(i);
    }
    let known = Box::pin(r.known(&cands)).await?;
    let (same, todo) = r.tell_apart(cands, &known);
    r.done += (same.len() + todo.len()) as u64;
    Box::pin(r.commit(Vec::new(), same)).await?;
    let cover_dir = album_folder(&dir.join("x"));
    let mut cover: Option<Option<PathBuf>> = None;
    let window = (r.lookahead * 2).max(2);
    let mut todo = todo;
    while !todo.is_empty() {
        r.point().await?;
        let rest = todo.split_off(window.min(todo.len()));
        let chunk = std::mem::replace(&mut todo, rest);
        let (current, done) = (chunk[0].path.to_string_lossy().into_owned(), r.done);
        r.progress(|p| {
            p.current = current;
            p.done = done;
        });
        let probe_paths: Vec<PathBuf> = chunk
            .iter()
            .filter(|c| c.class == FileClass::Audio && !wms_midi::is_midi_name(&c.path))
            .filter(|c| !wms_tunes::is_tune_name(&c.path))
            .map(|c| c.path.clone())
            .collect();
        let infos = Box::pin(r.probe_window(probe_paths.clone())).await;
        let mut by_path: HashMap<PathBuf, Option<MediaInfo>> = probe_paths.into_iter().zip(infos).collect();
        let mut jobs = Vec::new();
        for c in chunk {
            if matches!(c.class, FileClass::DiscImage | FileClass::MaybeDiscImage) {
                let (p, s) = (c.path.clone(), c.size);
                match Box::pin(r.blocking(move || image_kind(&p, s))).await? {
                    Some(k) => jobs.push(Job::of(disc_track(&c, k))),
                    None => r.failed_file(&c.path, "This file isn't a disc, so it was left out."),
                }
                continue;
            }
            let midi = if wms_midi::is_midi_name(&c.path) {
                let path = c.path.clone();
                match Box::pin(r.blocking(move || read_midi(&path))).await? {
                    Ok(midi) => Some(midi),
                    Err(why) => {
                        r.failed_file(&c.path, &why);
                        continue;
                    }
                }
            } else {
                None
            };
            let tune = if wms_tunes::is_tune_name(&c.path) {
                let path = c.path.clone();
                match Box::pin(r.blocking(move || read_tune(&path))).await? {
                    Ok(tune) => Some(tune),
                    Err(why) => {
                        r.failed_file(&c.path, &why);
                        continue;
                    }
                }
            } else {
                None
            };
            let (said, info) = match tune {
                Some((said, probed)) => (Some(said), Some(probed)),
                None => (None, by_path.remove(&c.path).flatten()),
            };
            let path = c.path.clone();
            let native = Box::pin(r.blocking(move || read_tags_file(&path).ok().flatten())).await?;
            let mut tags = tags_of(info.as_ref(), native.as_ref().map(|n| &n.tags), &c.path, &r.roots);
            if let Some(title) = midi.as_ref().map(|m| &m.title).filter(|t| !t.trim().is_empty()) {
                tags.title = title.trim().to_owned();
            }
            if let Some(said) = &said {
                if !said.title.is_empty() {
                    tags.title.clone_from(&said.title);
                }
                if !said.author.is_empty() {
                    tags.artist.clone_from(&said.author);
                    tags.album_artist.clone_from(&said.author);
                }
                tags.year = said.year.map(Into::into).or(tags.year);
            }
            if cover.is_none() {
                let d = cover_dir.clone();
                let found = Box::pin(r.blocking(move || album_cover(&d))).await?;
                cover = Some(found);
            }
            let dir_cover = cover.clone().flatten();
            let embedded = native.as_ref().is_some_and(|n| n.has_picture).then(|| Pic {
                role: "cover",
                source: "embedded",
                location: c.key(),
            });
            let embedded = embedded.or_else(|| {
                info.as_ref().and_then(|i| i.cover()).map(|_| Pic {
                    role: "cover",
                    source: "embedded",
                    location: c.key(),
                })
            });
            let mut job = track_job(r, &c, info.as_ref(), &tags, embedded, dir_cover);
            if let Some(midi) = &midi {
                apply_midi(&mut job.draft, midi);
            }
            jobs.push(job);
        }
        Box::pin(r.commit(jobs, Vec::new())).await?;
    }
    Ok(())
}

fn disc_track(c: &Cand, k: DiscKind) -> Draft {
    let title = c.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut d = Draft::new("track", c.key(), title);
    d.describe = true;
    d.files = vec![c.file_row(None)];
    d.extra.insert("disc".into(), json!({"format": k.word(), "source": "image"}));
    d
}

fn track_job(
    r: &Runner,
    c: &Cand,
    info: Option<&MediaInfo>,
    t: &TrackTags,
    embedded: Option<Pic>,
    dir_cover: Option<PathBuf>,
) -> Job {
    let (artist, album) = containers(r.kind, t, embedded, dir_cover);
    let title = if t.title.is_empty() {
        c.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    } else {
        t.title.clone()
    };
    let mut d = Draft::new("track", c.key(), title);
    d.describe = true;
    d.reidentify = true;
    d.number = t.track.map(i64::from);
    d.disc_number = t.disc.map(i64::from);
    d.year = t.year.map(i64::from);
    d.artist = Some(if t.artist.is_empty() { artist.title.clone() } else { t.artist.clone() });
    d.album_artist = Some(artist.title.clone());
    d.album = Some(if t.album.is_empty() { String::new() } else { t.album.clone() });
    d.genres = t.genre.clone().map(|g| vec![g]);
    if let Some(i) = info {
        super::index::apply_probe(&mut d, i);
        d.markers = None;
    }
    if let Some(adv) = t.advisory {
        let country = r.opts.rating_country.as_deref();
        d.content_rating = Some(adv.rating().to_owned());
        d.min_age = Some(wms_core::ratings::age_for(adv.rating(), country).map_or(i64::from(adv.age()), i64::from));
    }
    if !t.isrc.is_empty() {
        d.extra.insert("isrc".into(), json!(t.isrc));
    }
    if !t.mbid.is_empty() {
        d.extra.insert("mbid".into(), json!(t.mbid));
    }
    d.files = vec![c.file_row(info)];
    Job { ancestors: vec![artist, album], draft: d, attach: None, made: None }
}

/// Whether the song a stem goes with is in the library already.
async fn owner_song_exists(r: &Runner, dir: &Path, base: &str) -> R<bool> {
    let (library, dir, base) = (r.library, dir.to_path_buf(), base.to_owned());
    Box::pin(r.read(move |c| {
        let prefix = format!("{}{}", dir.to_string_lossy(), std::path::MAIN_SEPARATOR);
        let mut q = c.prepare_cached(
            "SELECT m.path FROM media_files m JOIN items i ON i.id = m.item_id
             WHERE i.library_id = ?1 AND i.kind = 'track' AND substr(m.path, 1, ?3) = ?2",
        )?;
        for row in q.query_map(params![library, prefix, prefix.len() as i64], |r| r.get::<_, String>(0))? {
            let p = PathBuf::from(row?);
            if p.parent() == Some(dir.as_path())
                && p.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase() == base)
                && stem_owners(&p).iter().all(|o| o.base != base)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }))
    .await
}

// ------------------------------------------------------------------------------------------------ the end

/// The end of a music scan: songs in one album folder that name the same album become one album (LIB-077), and playlist
/// files become the songs they name (LIB-080).
pub(crate) async fn finish(r: &mut Runner) -> R<()> {
    let library = r.library;
    let folders = r
        .read(move |c| {
            let mut q = c.prepare(
                "SELECT m.path FROM media_files m JOIN items i ON i.id = m.item_id
                 WHERE i.library_id = ?1 AND i.kind = 'track' AND i.missing = 0 AND m.part = 0",
            )?;
            let mut set = BTreeSet::new();
            for row in q.query_map([library], |r| r.get::<_, String>(0))? {
                set.insert(album_folder(Path::new(&row?)));
            }
            Ok(set)
        })
        .await?;
    for folder in folders {
        r.point().await?;
        let (run, f) = (r.run, folder.clone());
        Box::pin(r.write(move |tx| unify(tx, library, &run, &f))).await?;
    }
    import_playlists(r).await
}

/// The keys of everything in a folder: from the first to before the second.
pub(crate) fn range(folder: &Path) -> (String, String) {
    let sep = std::path::MAIN_SEPARATOR;
    let lo = format!("{}{sep}", folder.to_string_lossy());
    let hi = format!("{}{}", folder.to_string_lossy(), char::from(sep as u8 + 1));
    (lo, hi)
}

/// Puts one album folder's songs together.
fn unify(tx: &Connection, library: i64, run: &Run, folder: &Path) -> Result<(), Error> {
    let (lo, hi) = range(folder);
    let mut tracks: Vec<Track> = Vec::new();
    let mut by_hand: HashSet<i64> = HashSet::new();
    {
        // A song an administrator put in an album counts as what it was before, and stays where they put it.
        let mut q = tx.prepare_cached(
            "SELECT i.id, m.path, i.title, coalesce(i.artist, ''),
                    coalesce(json_extract(x.baseline, '$.albumArtist'), i.album_artist, ''),
                    coalesce(json_extract(x.baseline, '$.album'), i.album, ''),
                    i.number, i.disc_number, i.year, coalesce(i.runtime_ms, 0),
                    json_extract(coalesce(x.owned, '{}'), '$.album') IS NOT NULL
             FROM items i JOIN media_files m ON m.item_id = i.id AND m.part = 0
               LEFT JOIN item_meta x ON x.item_id = i.id
             WHERE i.library_id = ?1 AND i.kind = 'track' AND i.missing = 0 AND m.path >= ?2 AND m.path < ?3",
        )?;
        for row in q.query_map(params![library, lo, hi], |r| {
            if r.get::<_, i64>(10)? != 0 {
                by_hand.insert(r.get::<_, i64>(0)?);
            }
            Ok(Track {
                id: r.get(0)?,
                path: PathBuf::from(r.get::<_, String>(1)?),
                title: r.get(2)?,
                artist: r.get(3)?,
                album_artist: r.get(4)?,
                album: r.get(5)?,
                track: r.get::<_, Option<i64>>(6)?.map(|n| n as u32),
                disc: r.get::<_, Option<i64>>(7)?.map(|n| n as u32),
                year: r.get::<_, Option<i64>>(8)?.map(|n| n as i32),
                genre: None,
                duration_secs: r.get::<_, i64>(9)? as f64 / 1000.0,
            })
        })? {
            let t = row?;
            if album_folder(&t.path) == folder {
                tracks.push(t);
            }
        }
    }
    if tracks.len() < 2 {
        return Ok(());
    }
    let before: Vec<(String, String)> = tracks.iter().map(|t| (t.album.clone(), t.album_artist.clone())).collect();
    if unify_folder_albums(&mut tracks) == 0 {
        return Ok(());
    }
    let at = crate::now();
    for (t, was) in tracks.iter().zip(before) {
        if by_hand.contains(&t.id) || (t.album.clone(), t.album_artist.clone()) == was {
            continue;
        }
        let owner = if t.album_artist.is_empty() { t.artist.clone() } else { t.album_artist.clone() };
        let owner = if owner.is_empty() { VARIOUS_ARTISTS.to_owned() } else { owner };
        let file = owner;
        let (owner, name) = crate::music_edit::renamed(tx, library, &file, &t.album)?;
        let mut artist = Draft::new("artist", artist_key(&owner), owner.clone());
        artist.describe = true;
        let artist_id = store::save(tx, library, &artist, run, at)?.id;
        let mut album = Draft::new(
            "album",
            album_key(&owner, &name),
            if name.is_empty() { UNKNOWN_ALBUM.into() } else { name.clone() },
        );
        album.parent = Some(artist_id);
        album.artist = Some(owner.clone());
        album.album_artist = Some(owner.clone());
        album.sort_title = sort_name(&album.title);
        album.describe = true;
        let album_id = store::save(tx, library, &album, run, at)?.id;
        tx.execute(
            "UPDATE items SET parent_id = ?2, album = ?3, album_artist = ?4, updated_at = ?5 WHERE id = ?1",
            params![t.id, album_id, name, owner, at],
        )?;
        if (&owner, &name) != (&file, &t.album) {
            crate::music_edit::led_from(tx, t.id, &file, &t.album)?;
        }
    }
    Ok(())
}

/// Playlist files in a library of music become the songs of the library they name, in order (LIB-080). A playlist can
/// name only songs in the library: web addresses and paths out of the library find nothing.
async fn import_playlists(r: &mut Runner) -> R<()> {
    let (library, token) = (r.library, r.run.token);
    Box::pin(r.write(move |tx| {
        tx.execute(
            "UPDATE playlist_files SET missing = 1 WHERE library_id = ?1 AND seen != ?2",
            params![library, token],
        )?;
        Ok::<_, Error>(())
    }))
    .await?;
    let lists = r
        .read(move |c| {
            let mut q = c.prepare("SELECT id, path FROM playlist_files WHERE library_id = ?1 AND missing = 0")?;
            Ok(q.query_map([library], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
                .collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    let roots = r.roots.clone();
    for (id, path) in lists {
        r.point().await?;
        let roots = roots.clone();
        let path = PathBuf::from(path);
        let p = path.clone();
        let bytes = r
            .blocking(move || {
                let md = std::fs::metadata(&p).ok()?;
                (md.is_file() && md.len() <= wms_scan::music::playlist::MAX_PLAYLIST_FILE as u64)
                    .then(|| std::fs::read(&p).ok())
                    .flatten()
            })
            .await?;
        let Some(bytes) = bytes else { continue };
        let format = playlist_format(&path.to_string_lossy()).unwrap_or("m3u");
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        let targets: Vec<PathBuf> = parse_entries(format, &bytes)
            .iter()
            .filter_map(|e| playlist_target(&dir, e))
            .filter(|t| wms_scan::names::paths::in_roots(t, &roots))
            .collect();
        let path2 = path.clone();
        Box::pin(r.write(move |tx| {
            let mut ids: HashMap<PathBuf, i64> = HashMap::new();
            for chunk in targets.chunks(400) {
                let marks = vec!["?"; chunk.len()].join(",");
                let strs: Vec<String> = chunk.iter().map(|p| p.to_string_lossy().into_owned()).collect();
                let mut q = tx.prepare(&format!(
                    "SELECT m.path, m.item_id FROM media_files m JOIN items i ON i.id = m.item_id
                     WHERE i.library_id = {library} AND i.kind = 'track' AND i.missing = 0 AND m.part = 0 AND m.path IN ({marks})"
                ))?;
                for row in q.query_map(params_from_iter(strs.iter()), |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
                    let (p, item) = row?;
                    ids.insert(PathBuf::from(p), item);
                }
            }
            // A playlist made on another system may spell a folder or file in other letters than the disk does ("Ada
            // Lowe" and "ada lowe" are one folder on Windows and macOS): what has no exact match is matched ignoring case.
            let loose: Vec<&PathBuf> = targets.iter().filter(|t| !ids.contains_key(*t)).collect();
            if !loose.is_empty() {
                let mut by_fold: HashMap<String, i64> = HashMap::new();
                let mut q = tx.prepare(&format!(
                    "SELECT m.path, m.item_id FROM media_files m JOIN items i ON i.id = m.item_id
                     WHERE i.library_id = {library} AND i.kind = 'track' AND i.missing = 0 AND m.part = 0"
                ))?;
                for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
                    let (p, item) = row?;
                    // The first spelling kept wins, so two files differing only in case stay deterministic.
                    by_fold.entry(p.to_lowercase()).or_insert(item);
                }
                for t in loose {
                    if let Some(item) = by_fold.get(&t.to_string_lossy().to_lowercase()) {
                        ids.insert(t.clone(), *item);
                    }
                }
            }
            let resolved = resolve_playlist(&path2, &bytes, |p| ids.contains_key(p));
            tx.execute("DELETE FROM playlist_songs WHERE playlist_id = ?1", [id])?;
            // The track list a rip leaves beside an album is the album's, not the owner's playlist.
            if !resolved.is_album_tracklist {
                for (n, song) in resolved.songs.iter().enumerate() {
                    if let Some(item) = ids.get(song) {
                        tx.execute(
                            "INSERT OR IGNORE INTO playlist_songs (playlist_id, position, item_id) VALUES (?1, ?2, ?3)",
                            params![id, n as i64, item],
                        )?;
                    }
                }
            }
            let songs: Vec<i64> = resolved.songs.iter().filter_map(|s| ids.get(s).copied()).collect();
            shelve(tx, &path2, &songs, resolved.is_album_tracklist)
        }))
        .await?;
    }
    Ok(())
}

/// A playlist file is also a collection everyone can open (LIB-080), owned by the first administrator. A later scan
/// brings its songs up to date and leaves the name alone. An album's own track list is not one.
fn shelve(tx: &Connection, path: &Path, songs: &[i64], tracklist: bool) -> Result<(), Error> {
    let owner: Option<i64> = tx
        .query_row("SELECT id FROM accounts WHERE role = 'admin' ORDER BY id LIMIT 1", [], |r| r.get(0))
        .optional()?;
    let Some(owner) = owner else { return Ok(()) }; // nobody to give it to yet: a later scan will
    let from = format!("Playlist file: {}", path.display());
    if tracklist {
        tx.execute("DELETE FROM collections WHERE owner_id = ?1 AND description = ?2", params![owner, from])?;
        return Ok(());
    }
    if songs.is_empty() {
        return Ok(());
    }
    let at = crate::now();
    let found: Option<i64> = tx
        .query_row("SELECT id FROM collections WHERE owner_id = ?1 AND description = ?2", params![owner, from], |r| {
            r.get(0)
        })
        .optional()?;
    let id = match found {
        Some(id) => {
            tx.execute("DELETE FROM collection_items WHERE collection_id = ?1", [id])?;
            id
        }
        None => {
            let name: String =
                path.file_stem().map(|s| s.to_string_lossy().chars().take(200).collect()).unwrap_or_default();
            tx.execute(
                "INSERT INTO collections (owner_id, name, description, shared, created_at, updated_at)
                 VALUES (?1, ?2, ?3, 1, ?4, ?4)",
                params![owner, name, from, at],
            )?;
            tx.last_insert_rowid()
        }
    };
    // A manual list keeps the order its titles were put in.
    for item in songs {
        tx.execute(
            "INSERT OR IGNORE INTO collection_items (collection_id, item_id, added_at) VALUES (?1, ?2, ?3)",
            params![id, item, at],
        )?;
    }
    Ok(())
}
