// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who made the videos of a creators' library: the file beside the video says, or the first folder under the library.
//! What is read here goes into the creator's own record and the video's, never over what a person typed.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use wms_db::rusqlite::{Connection, OptionalExtension, params};
use wms_scan::names::creators::{date_in_name, platform_name, upload_date};
use wms_scan::names::{CreatorPath, LibraryKind};
use wms_scan::sidecars::json::{VideoSidecar, video_sidecar_for};
use wms_scan::sidecars::nfo::{self, NfoKind, NfoSettings};
use wms_scan::sidecars::{MAX_JSON, clean, read_sidecar};

use super::index::Cand;
use crate::Error;
use crate::comments::{ImportedComment, replace_imported};

/// The name of a creator nothing names.
const UNKNOWN: &str = "Unknown creator";

/// A creator, as a scan or an administrator names them.
#[derive(Debug, Clone, Default)]
pub(crate) struct Who {
    /// The channel's own id, when the source gave one.
    pub key: Option<String>,
    pub name: String,
    pub handle: String,
    pub description: String,
    pub platform: String,
    pub url: String,
    /// Their folder, when they have one of their own.
    pub folder: String,
    pub avatar: String,
    pub banner: String,
}

/// What a scan knows of one creator's video.
#[derive(Debug, Clone, Default)]
pub(crate) struct Made {
    pub who: Who,
    pub platform: String,
    pub source_url: String,
    pub upload_date: String,
    pub playlist: String,
    pub vertical: bool,
    pub orig_views: i64,
    pub orig_likes: i64,
    pub tags: Vec<String>,
    /// Free details, a JSON object of names and texts.
    pub custom: String,
    pub comments: Vec<ImportedComment>,
}

/// The file an owner may put in a creator's folder to say who they are.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Channel {
    name: String,
    channel: String,
    handle: String,
    description: String,
    platform: String,
    url: String,
}

/// The first of `names` that is a picture in a folder.
fn picture(files: &[(String, PathBuf)], names: &[&str]) -> String {
    names
        .iter()
        .flat_map(|n| ["jpg", "jpeg", "png", "webp", "gif"].map(|ext| format!("{n}.{ext}")))
        .find_map(|name| files.iter().find(|(f, _)| *f == name))
        .map(|(_, p)| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Reads a creator's own folder: their pictures, and what `channel.json` says of them.
fn read_folder(who: &mut Who, dir: &Path) {
    who.folder = dir.to_string_lossy().into_owned();
    let files: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| (e.file_name().to_string_lossy().to_lowercase(), e.path()))
        .collect();
    who.avatar = picture(&files, &["avatar", "channel", "profile", "folder", "poster", "cover"]);
    who.banner = picture(&files, &["banner", "fanart", "backdrop", "header"]);
    let said = ["channel.json", "creator.json", "channel.info.json"]
        .iter()
        .find_map(|n| files.iter().find(|(f, _)| f == n))
        .and_then(|(_, p)| read_sidecar(p, MAX_JSON).ok())
        .and_then(|b| serde_json::from_slice::<Channel>(&b).ok());
    let Some(said) = said else { return };
    let take = |to: &mut String, from: String| {
        if !from.is_empty() {
            *to = from;
        }
    };
    take(&mut who.description, clean::text(&said.description, 8000));
    take(&mut who.handle, clean::line(&said.handle, 200));
    take(&mut who.platform, clean::line(&said.platform, 80));
    take(&mut who.url, clean::url(&said.url).unwrap_or_default());
    take(&mut who.name, clean::line(if said.name.is_empty() { &said.channel } else { &said.name }, 200));
}

fn first(all: &[&str]) -> String {
    all.iter().find(|x| !x.is_empty()).map(|x| (*x).to_owned()).unwrap_or_default()
}

/// Everything there is to know of who made a video, from its name, its folder and the files beside it.
pub(crate) fn read(
    kind: LibraryKind,
    roots: &[PathBuf],
    file: &Cand,
    path: Option<&CreatorPath>,
    size: Option<(i64, i64)>,
) -> Made {
    let side = video_sidecar_for(&file.path).0.unwrap_or_default();
    let VideoSidecar { artist, creator, channel, uploader, .. } = &side;
    let stem = file.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let named = path.map(|p| p.creator.clone()).unwrap_or_default();
    let mut who = Who {
        key: Some(side.channel_id.to_lowercase()).filter(|k| !k.is_empty()),
        name: first(&[artist, creator, channel, uploader, &named]),
        handle: side.handle.clone(),
        url: side.channel_url.clone(),
        ..Who::default()
    };
    let platform = platform_name(&side.platform);
    who.platform = platform.clone();
    let mut made = Made {
        platform,
        source_url: side.url.clone(),
        playlist: first(&[&side.playlist, &side.album, path.and_then(|p| p.playlist.as_deref()).unwrap_or("")]),
        vertical: size.is_some_and(|(w, h)| w > 0 && h > w),
        orig_views: side.views,
        orig_likes: side.likes,
        tags: crate::videos::tidy_tags(&side.tags),
        custom: serde_json::to_string(&side.custom).unwrap_or_else(|_| "{}".into()),
        comments: side
            .comments
            .iter()
            .map(|c| ImportedComment {
                author: c.author.clone(),
                text: c.text.clone(),
                written_at: c.written_at,
                likes: c.likes,
            })
            .collect(),
        ..Made::default()
    };
    let mut said_year = None;
    if kind == LibraryKind::Musicvideos {
        // The usual file beside a music video says who sings it and which album it goes with.
        let nfo = file.path.with_extension("nfo");
        if let Ok(Some(n)) = nfo::read_file(&nfo, Some(NfoKind::MusicVideo), NfoSettings::default()) {
            let facts = n.music_video_facts();
            if let Some(artist) = facts.artist {
                who.name = artist;
                who.key = None;
            }
            made.playlist = facts.album.unwrap_or(made.playlist);
            said_year = facts.year;
        }
    }
    let day_of = |seconds: i64| jiff::Timestamp::from_second(seconds).ok().map(|t| t.strftime("%Y-%m-%d").to_string());
    made.upload_date = upload_date(&side.date)
        .or_else(|| side.at.and_then(day_of))
        .or_else(|| said_year.map(|y| format!("{y:04}-01-01")))
        .or_else(|| date_in_name(&stem))
        .or_else(|| day_of(file.mtime_ns.div_euclid(1_000_000_000)))
        .unwrap_or_default();
    // A folder is the creator's own when it is the one the video's path named them after. The library's top folder, and a
    // folder of many artists' music videos, are nobody's.
    if let Some(p) = path
        && !roots.contains(&p.dir)
        && p.dir.file_name().is_some_and(|n| n.to_string_lossy() == p.creator)
    {
        read_folder(&mut who, &p.dir);
    }
    made.who = who;
    made
}

/// The creator in a library, made when there is none yet. What is empty in their record is filled in; what is there
/// stays, so an administrator's edits do too.
pub(crate) fn ensure(c: &Connection, library: i64, who: &Who, at: i64) -> Result<i64, Error> {
    let name = if who.name.trim().is_empty() { UNKNOWN } else { who.name.trim() };
    let by_name = name.to_lowercase();
    let key = who.key.clone().unwrap_or_else(|| by_name.clone());
    let mut found: Option<i64> = c
        .query_row("SELECT id FROM creators WHERE library_id = ?1 AND key = ?2", params![library, key], |r| r.get(0))
        .optional()?;
    if found.is_none() {
        // The same person under another key: a video with nothing beside it is named after its folder, and one with a
        // file beside it after the channel's id.
        let mut q = c.prepare_cached(
            "SELECT id, key FROM creators WHERE library_id = ?1
               AND (name = ?2 COLLATE NOCASE OR key = ?3 OR (?4 <> '' AND folder = ?4)) ORDER BY id LIMIT 1",
        )?;
        let other: Option<(i64, String)> =
            q.query_row(params![library, name, by_name, who.folder], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        if let Some((id, old)) = other {
            let old_is_a_name = !old.is_empty()
                && c.query_row(
                    "SELECT lower(name) = ?2 OR folder LIKE '%/' || ?2 FROM creators WHERE id = ?1",
                    params![id, old],
                    |r| r.get::<_, bool>(0),
                )?;
            if who.key.is_none() {
                found = Some(id);
            } else if old_is_a_name {
                c.execute("UPDATE creators SET key = ?2 WHERE id = ?1", params![id, key])?;
                found = Some(id);
            }
            // Two channels with ids of their own are two creators, whatever they are called.
        }
    }
    let Some(id) = found else {
        c.execute(
            "INSERT INTO creators (library_id, key, name, handle, description, avatar, banner, platform, url, folder,
               added_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
            params![
                library,
                key,
                name,
                who.handle,
                who.description,
                who.avatar,
                who.banner,
                who.platform,
                who.url,
                who.folder,
                at
            ],
        )?;
        return Ok(c.last_insert_rowid());
    };
    c.execute(
        "UPDATE creators SET handle = CASE handle WHEN '' THEN ?2 ELSE handle END,
           description = CASE description WHEN '' THEN ?3 ELSE description END,
           avatar = CASE avatar WHEN '' THEN ?4 ELSE avatar END, banner = CASE banner WHEN '' THEN ?5 ELSE banner END,
           platform = CASE platform WHEN '' THEN ?6 ELSE platform END, url = CASE url WHEN '' THEN ?7 ELSE url END,
           folder = CASE folder WHEN '' THEN ?8 ELSE folder END
         WHERE id = ?1",
        params![id, who.handle, who.description, who.avatar, who.banner, who.platform, who.url, who.folder],
    )?;
    Ok(id)
}

/// Puts a video with its creator. Details an administrator typed stay as they typed them.
pub(crate) fn keep(c: &Connection, item: i64, made: &Made, at: i64) -> Result<(), Error> {
    // A title that was moved to another library has its creator there.
    let library: i64 = c.query_row("SELECT library_id FROM items WHERE id = ?1", [item], |r| r.get(0))?;
    let edited: Option<bool> =
        c.query_row("SELECT edited FROM creator_items WHERE item_id = ?1", [item], |r| r.get(0)).optional()?;
    if edited == Some(true) {
        c.execute("UPDATE creator_items SET vertical = ?2 WHERE item_id = ?1", params![item, made.vertical])?;
        // The scan read the year from the file again: the day they typed says which year it is.
        c.execute(
            "UPDATE items SET year = (SELECT CAST(substr(upload_date, 1, 4) AS INTEGER) FROM creator_items
               WHERE item_id = ?1) WHERE id = ?1 AND EXISTS (SELECT 1 FROM creator_items
               WHERE item_id = ?1 AND length(upload_date) >= 4)",
            [item],
        )?;
        // And the creator they chose is still its studio and its artist.
        c.execute(
            "UPDATE items SET studios = json_array(cr.name), artist = cr.name
             FROM creator_items ci JOIN creators cr ON cr.id = ci.creator_id
             WHERE ci.item_id = items.id AND items.id = ?1",
            [item],
        )?;
    } else {
        let creator = ensure(c, library, &made.who, at)?;
        c.execute(
            "INSERT INTO creator_items (item_id, creator_id, platform, vertical, upload_date, playlist, source_url,
               orig_views, orig_likes, custom) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (item_id) DO UPDATE SET creator_id = excluded.creator_id, platform = excluded.platform,
               vertical = excluded.vertical, upload_date = excluded.upload_date, playlist = excluded.playlist,
               source_url = excluded.source_url, orig_views = excluded.orig_views, orig_likes = excluded.orig_likes,
               custom = excluded.custom",
            params![
                item,
                creator,
                made.platform,
                made.vertical,
                made.upload_date,
                made.playlist,
                made.source_url,
                made.orig_views,
                made.orig_likes,
                made.custom
            ],
        )?;
        // The creator is the video's studio, and what the source tagged it with are its tags.
        c.execute(
            "UPDATE items SET studios = json_array((SELECT name FROM creators WHERE id = ?2)),
               artist = (SELECT name FROM creators WHERE id = ?2),
               tags = CASE WHEN ?3 = '[]' THEN tags ELSE ?3 END WHERE id = ?1",
            params![item, creator, serde_json::to_string(&made.tags).unwrap_or_else(|_| "[]".into())],
        )?;
    }
    if !made.comments.is_empty() {
        replace_imported(c, item, made.comments.clone())?;
    }
    Ok(())
}
