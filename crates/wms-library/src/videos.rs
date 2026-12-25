// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The videos of creators: short videos, channel videos and music videos. Each is a title like any other, so playing it,
//! its place and the limits work as everywhere else; here is what it has on top, such as who made it, when it was
//! first shown, and how it did where it came from.

use std::collections::HashMap;
use std::collections::{BTreeMap, HashSet};

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use wms_scan::names::creators::upload_date;

use crate::creators::CREATOR_LIBRARIES;
use crate::items::{self, FROM, Item};
use crate::scan::creators::{Who, ensure};
use crate::{Error, Library, now};

/// A video this long is a long one: a concert, not a clip.
const LONG_MS: i64 = 20 * 60 * 1000;
/// The most free details one video keeps, as JSON.
const MAX_CUSTOM: usize = 16 << 10;
/// The most tags one video keeps.
const MAX_TAGS: usize = 40;

/// One creator's video.
#[derive(Debug, Clone, PartialEq)]
pub struct Video {
    /// The title.
    pub item: Item,
    /// Who made it.
    pub creator_id: i64,
    /// Their name.
    pub creator: String,
    /// Whether they have a picture.
    pub has_avatar: bool,
    /// Where it came from.
    pub platform: String,
    /// Its page there.
    pub source_url: String,
    /// The day it was first shown, `YYYY-MM-DD`.
    pub upload_date: String,
    /// The playlist it is in.
    pub playlist: String,
    /// It is taller than it is wide.
    pub vertical: bool,
    /// Plays on this server.
    pub views: i64,
    /// Plays where it came from, when it was archived.
    pub orig_views: i64,
    /// Likes on this server.
    pub likes: i64,
    /// Likes where it came from.
    pub orig_likes: i64,
    /// Comments, those that came with it too.
    pub comments: i64,
    /// What this account said: 1 liked, -1 disliked, 0 neither.
    pub reaction: i64,
    /// Free details.
    pub custom: BTreeMap<String, String>,
}

/// The order of a list of videos.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VideoSort {
    /// The newest first.
    #[default]
    Latest,
    /// The oldest first.
    Oldest,
    /// The most played first, there and here together.
    Popular,
    /// By title.
    Title,
    /// By creator, then title.
    Creator,
}

/// Which videos to list.
#[derive(Debug, Clone, Default)]
pub struct VideoQuery {
    /// Only this library.
    pub library: Option<i64>,
    /// Only this creator.
    pub creator: Option<i64>,
    /// Only this playlist; empty for those in none.
    pub playlist: Option<String>,
    /// Only with this tag.
    pub tag: Option<String>,
    /// Only from this place.
    pub platform: Option<String>,
    /// Words in the title, the description, the tags or the creator's name.
    pub search: Option<String>,
    /// Only upright (true) or only wide (false) ones.
    pub vertical: Option<bool>,
    /// Only of 20 minutes or more (true), or only shorter (false).
    pub long: Option<bool>,
    /// Only of creators the viewer follows.
    pub subscribed: bool,
    /// Only those the viewer liked.
    pub liked: bool,
    /// Only those the viewer played, the last first.
    pub history: bool,
    /// The order.
    pub sort: VideoSort,
    /// At most this many.
    pub limit: u32,
    /// How many to pass over.
    pub offset: u32,
}

/// What an administrator puts on a video. What is left out stays.
#[derive(Debug, Clone, Default)]
pub struct VideoChange {
    /// Where it came from, up to 80 characters.
    pub platform: Option<String>,
    /// Its page there: a web address, or empty.
    pub source_url: Option<String>,
    /// The day it was first shown, or empty.
    pub upload_date: Option<String>,
    /// Its tags.
    pub tags: Option<Vec<String>>,
    /// Its playlist.
    pub playlist: Option<String>,
    /// Who made it, by name.
    pub creator: Option<String>,
    /// Free details, all of them.
    pub custom: Option<BTreeMap<String, String>>,
}

/// A library of creators' videos the viewer may see.
fn a_creators_library(c: &Connection, viewer: &Viewer, library: i64) -> Result<(), Error> {
    let kind: Option<String> =
        c.query_row("SELECT kind FROM libraries WHERE id = ?1", [library], |r| r.get(0)).optional()?;
    let holds = kind.is_some_and(|k| CREATOR_LIBRARIES.contains(&k.as_str()));
    if holds && viewer.limits.allows_library(library) { Ok(()) } else { Err(Error::NotFound) }
}

fn like(words: &str) -> Value {
    Value::Text(format!("%{}%", words.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")))
}

/// What a card says of the creator's video it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct CreatorMark {
    /// Who made it.
    pub creator_id: i64,
    /// Their name.
    pub creator: String,
    /// Whether they have a picture.
    pub has_avatar: bool,
    /// The day it was first shown, `YYYY-MM-DD`; empty when unknown.
    pub upload_date: String,
    /// Plays here and where it came from.
    pub views: i64,
}

/// What a video has on top of being a title.
fn dressed(c: &Connection, viewer: &Viewer, item: Item) -> Result<Video, Error> {
    let mut q = c.prepare_cached(
        "SELECT ci.creator_id, cr.name, cr.avatar <> '', ci.platform, ci.source_url, ci.upload_date, ci.playlist,
           ci.vertical, (SELECT coalesce(sum(plays), 0) FROM item_stats WHERE item_id = ci.item_id), ci.orig_views,
           (SELECT count(*) FROM item_reactions WHERE item_id = ci.item_id AND value > 0), ci.orig_likes,
           (SELECT count(*) FROM item_comments WHERE item_id = ci.item_id),
           coalesce((SELECT value FROM item_reactions WHERE item_id = ci.item_id AND account_id = ?2), 0), ci.custom
         FROM creator_items ci JOIN creators cr ON cr.id = ci.creator_id WHERE ci.item_id = ?1",
    )?;
    let id = item.id;
    let found = q
        .query_row(params![id, viewer.account.id], |r| {
            Ok(Video {
                item,
                creator_id: r.get(0)?,
                creator: r.get(1)?,
                has_avatar: r.get(2)?,
                platform: r.get(3)?,
                source_url: r.get(4)?,
                upload_date: r.get(5)?,
                playlist: r.get(6)?,
                vertical: r.get(7)?,
                views: r.get(8)?,
                orig_views: r.get(9)?,
                likes: r.get(10)?,
                orig_likes: r.get(11)?,
                comments: r.get(12)?,
                reaction: r.get(13)?,
                custom: serde_json::from_str(&r.get::<_, String>(14)?).unwrap_or_default(),
            })
        })
        .optional()?;
    found.ok_or(Error::NotFound)
}

fn one(c: &Connection, viewer: &Viewer, id: i64) -> Result<Video, Error> {
    dressed(c, viewer, items::get(c, viewer, id)?)
}

/// One page, and whether there is more.
fn list(c: &Connection, viewer: &Viewer, q: &VideoQuery) -> Result<(Vec<Video>, bool), Error> {
    let account = Value::Integer(viewer.account.id);
    let (mut join, mut args) = (String::new(), Vec::new());
    if q.history {
        join.push_str(" JOIN item_stats h ON h.item_id = i.id AND h.account_id = ?");
        args.push(account.clone());
    }
    let (limits_sql, limit_args) = items::limits(viewer);
    let mut wanted = format!("i.missing = 0 AND i.hidden = 0 AND ({limits_sql})");
    args.extend(limit_args);
    let mut and = |sql: &str, values: Vec<Value>| {
        wanted.push_str(" AND ");
        wanted.push_str(sql);
        args.extend(values);
    };
    if let Some(library) = q.library {
        a_creators_library(c, viewer, library)?;
        and("i.library_id = ?", vec![Value::Integer(library)]);
    }
    if let Some(creator) = q.creator {
        and("ci.creator_id = ?", vec![Value::Integer(creator)]);
    }
    if let Some(playlist) = &q.playlist {
        and("ci.playlist = ?", vec![Value::Text(playlist.clone())]);
    }
    if let Some(tag) = &q.tag {
        and(
            "EXISTS (SELECT 1 FROM json_each(i.tags) t WHERE t.value = ? COLLATE NOCASE)",
            vec![Value::Text(tag.clone())],
        );
    }
    if let Some(platform) = &q.platform {
        and("ci.platform = ? COLLATE NOCASE", vec![Value::Text(platform.clone())]);
    }
    if let Some(words) = q.search.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
        and(
            "(i.title LIKE ? ESCAPE '\\' OR i.overview LIKE ? ESCAPE '\\' OR cr.name LIKE ? ESCAPE '\\'
              OR EXISTS (SELECT 1 FROM json_each(i.tags) t WHERE t.value LIKE ? ESCAPE '\\'))",
            vec![like(words); 4],
        );
    }
    if let Some(vertical) = q.vertical {
        and("ci.vertical = ?", vec![Value::Integer(i64::from(vertical))]);
    }
    if let Some(long) = q.long {
        and(&format!("(coalesce(i.runtime_ms, 0) >= {LONG_MS}) = ?"), vec![Value::Integer(i64::from(long))]);
    }
    if q.subscribed {
        and("ci.creator_id IN (SELECT creator_id FROM creator_subs WHERE account_id = ?)", vec![account.clone()]);
    }
    if q.liked {
        and("i.id IN (SELECT item_id FROM item_reactions WHERE account_id = ? AND value > 0)", vec![account]);
    }
    let order = match q.sort {
        _ if q.history => "h.last_at DESC, i.id DESC",
        VideoSort::Latest => "ci.upload_date DESC, i.id DESC",
        VideoSort::Oldest => "ci.upload_date, i.id",
        VideoSort::Popular => {
            "ci.orig_views + (SELECT coalesce(sum(plays), 0) FROM item_stats WHERE item_id = i.id) DESC, i.id DESC"
        }
        VideoSort::Title => "i.sort_title COLLATE NOCASE, i.id",
        VideoSort::Creator => "cr.name COLLATE NOCASE, i.sort_title COLLATE NOCASE, i.id",
    };
    let sql = format!(
        "SELECT i.id FROM {FROM} JOIN creator_items ci ON ci.item_id = i.id JOIN creators cr ON cr.id = ci.creator_id
         {join} WHERE {wanted} ORDER BY {order} LIMIT ? OFFSET ?"
    );
    args.push(Value::Integer(i64::from(q.limit) + 1));
    args.push(Value::Integer(i64::from(q.offset)));
    let mut ids: Vec<i64> =
        c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?;
    let more = ids.len() > q.limit as usize;
    ids.truncate(q.limit as usize);
    Ok((ids.into_iter().map(|id| one(c, viewer, id)).collect::<Result<_, _>>()?, more))
}

/// What to watch after a video: the rest of its playlist, then videos that share its tags, then its creator's, then what
/// is played most.
fn related(c: &Connection, viewer: &Viewer, id: i64, limit: usize) -> Result<Vec<Video>, Error> {
    let own = one(c, viewer, id)?;
    let tags: String = c.query_row("SELECT tags FROM items WHERE id = ?1", [id], |r| r.get(0))?;
    let tags: Vec<String> = serde_json::from_str(&tags).unwrap_or_default();
    let mut seen = HashSet::from([id]);
    let mut out: Vec<Video> = Vec::new();
    let base = VideoQuery { library: Some(own.item.library_id), limit: limit as u32 + 1, ..VideoQuery::default() };
    let mut take = |q: VideoQuery, most: usize| -> Result<(), Error> {
        if out.len() < most {
            for v in list(c, viewer, &q)?.0 {
                if out.len() < limit && seen.insert(v.item.id) {
                    out.push(v);
                }
            }
        }
        Ok(())
    };
    if !own.playlist.is_empty() {
        take(VideoQuery { playlist: Some(own.playlist.clone()), sort: VideoSort::Oldest, ..base.clone() }, limit)?;
    }
    for tag in &tags {
        take(VideoQuery { tag: Some(tag.clone()), ..base.clone() }, limit / 2)?;
    }
    take(VideoQuery { creator: Some(own.creator_id), ..base.clone() }, limit)?;
    take(VideoQuery { sort: VideoSort::Popular, ..base }, limit)?;
    Ok(out)
}

/// Tags as a person types them: no leading `#`, no repeats, none empty or too long.
pub(crate) fn tidy_tags(tags: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    tags.iter()
        .map(|t| t.trim().trim_start_matches('#').trim().replace('|', " "))
        .filter(|t| !t.is_empty() && t.chars().count() <= 80 && seen.insert(t.to_lowercase()))
        .take(MAX_TAGS)
        .collect()
}

fn text(field: &str, value: &str, most: usize) -> Result<String, Error> {
    let value = value.trim();
    if value.chars().count() > most || value.chars().any(char::is_control) {
        return Err(Error::invalid(field, "That text is too long, or has characters that can't be shown."));
    }
    Ok(value.to_owned())
}

fn change_video(tx: &Connection, id: i64, change: &VideoChange) -> Result<i64, Error> {
    let library: Option<i64> = tx
        .query_row(
            "SELECT i.library_id FROM items i JOIN creator_items ci ON ci.item_id = i.id WHERE i.id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    let library = library.ok_or(Error::NotFound)?;
    let set = |column: &str, value: &str| {
        tx.execute(&format!("UPDATE creator_items SET {column} = ?2 WHERE item_id = ?1"), params![id, value])
    };
    if let Some(platform) = &change.platform {
        set("platform", &text("platform", platform, 80)?)?;
    }
    if let Some(url) = &change.source_url {
        let url = url.trim();
        let url = if url.is_empty() {
            String::new()
        } else {
            wms_scan::sidecars::clean::url(url)
                .ok_or_else(|| Error::invalid("sourceUrl", "The source has to be a web address (http or https)."))?
        };
        set("source_url", &url)?;
    }
    if let Some(day) = &change.upload_date {
        let day = day.trim();
        let day = if day.is_empty() {
            String::new()
        } else {
            upload_date(day).ok_or_else(|| Error::invalid("uploadDate", "The date has to look like 2024-05-31."))?
        };
        set("upload_date", &day)?;
        let year: Option<i64> = day.get(..4).and_then(|y| y.parse().ok());
        tx.execute("UPDATE items SET year = ?2 WHERE id = ?1", params![id, year])?;
    }
    if let Some(playlist) = &change.playlist {
        set("playlist", &text("playlist", playlist, 200)?)?;
    }
    if let Some(custom) = &change.custom {
        let custom = serde_json::to_string(custom).unwrap_or_default();
        if custom.len() > MAX_CUSTOM {
            return Err(Error::invalid("custom", "Free details take up to 16 KB."));
        }
        set("custom", &custom)?;
    }
    if let Some(tags) = &change.tags {
        let tags = serde_json::to_string(&tidy_tags(tags)).unwrap_or_else(|_| "[]".into());
        tx.execute("UPDATE items SET tags = ?2 WHERE id = ?1", params![id, tags])?;
    }
    if let Some(name) = &change.creator {
        let name = text("creator", name, 200)?;
        if name.is_empty() {
            return Err(Error::invalid("creator", "A creator needs a name."));
        }
        let creator = ensure(tx, library, &Who { name, ..Who::default() }, now())?;
        tx.execute("UPDATE creator_items SET creator_id = ?2 WHERE item_id = ?1", params![id, creator])?;
        tx.execute(
            "UPDATE items SET studios = json_array(c.name), artist = c.name FROM creators c
             WHERE items.id = ?1 AND c.id = ?2",
            params![id, creator],
        )?;
    }
    tx.execute("UPDATE creator_items SET edited = 1 WHERE item_id = ?1", [id])?;
    tx.execute("UPDATE items SET updated_at = ?2 WHERE id = ?1", params![id, now()])?;
    Ok(library)
}

impl Library {
    /// The creators' marks of these titles, by title. The caller has already read them under the viewer's limits.
    pub async fn creator_marks(&self, ids: Vec<i64>) -> Result<HashMap<i64, CreatorMark>, Error> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        self.db
            .read(move |c| {
                let marks = vec!["?"; ids.len()].join(", ");
                let sql = format!(
                    "SELECT ci.item_id, ci.creator_id, cr.name, cr.avatar <> '', ci.upload_date, ci.orig_views +
                           (SELECT coalesce(sum(plays), 0) FROM item_stats WHERE item_id = ci.item_id)
                         FROM creator_items ci JOIN creators cr ON cr.id = ci.creator_id WHERE ci.item_id IN ({marks})"
                );
                let found = c
                    .prepare(&sql)?
                    .query_map(params_from_iter(&ids), |r| {
                        let mark = CreatorMark {
                            creator_id: r.get(1)?,
                            creator: r.get(2)?,
                            has_avatar: r.get(3)?,
                            upload_date: r.get(4)?,
                            views: r.get(5)?,
                        };
                        Ok((r.get(0)?, mark))
                    })?
                    .collect::<Result<_, _>>()?;
                Ok::<_, Error>(found)
            })
            .await
    }

    /// One page of creators' videos the viewer may see, and whether there is more.
    pub async fn videos(&self, viewer: &Viewer, query: VideoQuery) -> Result<(Vec<Video>, bool), Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| list(c, &viewer, &query)).await
    }

    /// One creator's video the viewer may see.
    pub async fn video(&self, viewer: &Viewer, id: i64) -> Result<Video, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| one(c, &viewer, id)).await
    }

    /// What to watch after a video.
    pub async fn related_videos(&self, viewer: &Viewer, id: i64, limit: u32) -> Result<Vec<Video>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| related(c, &viewer, id, limit as usize)).await
    }

    /// The tags most of the videos the viewer may see have, the most used first.
    pub async fn video_tags(&self, viewer: &Viewer, library: i64, limit: u32) -> Result<Vec<String>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                a_creators_library(c, &viewer, library)?;
                let (limits_sql, limit_args) = items::limits(&viewer);
                let mut args = vec![Value::Integer(library)];
                args.extend(limit_args);
                args.push(Value::Integer(i64::from(limit)));
                let sql = format!(
                    "SELECT t.value FROM {FROM} JOIN creator_items ci ON ci.item_id = i.id, json_each(i.tags) t
                     WHERE i.library_id = ? AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql})
                     GROUP BY lower(t.value) ORDER BY count(*) DESC, lower(t.value) LIMIT ?"
                );
                Ok(c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// Changes a video's own details. The caller has made sure the viewer runs the server.
    pub async fn edit_video(&self, viewer: &Viewer, id: i64, change: VideoChange) -> Result<Video, Error> {
        let viewer = viewer.clone();
        let (library, video) = self
            .db
            .write(move |tx| {
                let library = change_video(tx, id, &change)?;
                Ok::<_, Error>((library, one(tx, &viewer, id)?))
            })
            .await?;
        self.items_changed(library, &[id]).await;
        Ok(video)
    }
}
