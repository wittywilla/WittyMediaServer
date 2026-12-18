// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Creators: the people or channels that made the short videos, channel videos and music videos of a library. A
//! creator is shown only with the videos the viewer may see, and one with none isn't there for them at all.

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, Row, params_from_iter, types::Value};

use crate::items::{self, FROM};
use crate::{Error, Library, now};

/// The library kinds that hold creators' videos.
pub const CREATOR_LIBRARIES: [&str; 3] = ["shorts", "channels", "musicvideos"];

/// One person or channel in a library.
#[derive(Debug, Clone, PartialEq)]
pub struct Creator {
    /// Its number.
    pub id: i64,
    /// Its library.
    pub library_id: i64,
    /// Its name.
    pub name: String,
    /// Its handle on the platform.
    pub handle: String,
    /// What it says about itself.
    pub description: String,
    /// Where its videos came from.
    pub platform: String,
    /// Its page there.
    pub url: String,
    /// Whether it has a picture of itself.
    pub has_avatar: bool,
    /// Whether it has a banner.
    pub has_banner: bool,
    /// How many videos the viewer may see.
    pub videos: i64,
    /// Whether the viewer follows it.
    pub subscribed: bool,
    /// How many accounts follow it.
    pub subscribers: i64,
    /// The newest upload date of its videos, as the source wrote it.
    pub latest: String,
    /// When it last changed.
    pub updated_at: i64,
}

/// A playlist on a creator's page.
#[derive(Debug, Clone, PartialEq)]
pub struct CreatorPlaylist {
    /// Its name.
    pub name: String,
    /// How many videos of it the viewer may see.
    pub count: i64,
    /// A video of it to take a picture from.
    pub cover_id: i64,
}

/// What to list.
#[derive(Debug, Clone, Default)]
pub struct CreatorQuery {
    /// Only this library.
    pub library: Option<i64>,
    /// Words in the name.
    pub search: Option<String>,
    /// Only those the viewer follows.
    pub subscribed: bool,
}

/// What an administrator may change. What is left out stays.
#[derive(Debug, Clone, Default)]
pub struct CreatorChange {
    /// Its name, up to 200 characters, never empty.
    pub name: Option<String>,
    /// Up to 200 characters.
    pub handle: Option<String>,
    /// Up to 8000 characters.
    pub description: Option<String>,
    /// Up to 80 characters.
    pub platform: Option<String>,
    /// A web address (http or https) of up to 2000 characters, or empty.
    pub url: Option<String>,
}

/// The creators the viewer can see, over the titles' own tables so that limits apply.
fn read(c: &Connection, viewer: &Viewer, extra: &str, extra_args: Vec<Value>) -> Result<Vec<Creator>, Error> {
    let (limits_sql, limit_args) = items::limits(viewer);
    // The statement names the viewer's account twice and the limits twice, in the order they appear.
    let mut args = vec![Value::Integer(viewer.account.id)];
    args.extend(limit_args.iter().cloned());
    args.extend(extra_args);
    args.extend(limit_args);
    let visible = format!(
        "SELECT count(*) FROM {FROM} JOIN creator_items ci ON ci.item_id = i.id
         WHERE ci.creator_id = c.id AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql})"
    );
    let sql = format!(
        "SELECT c.id, c.library_id, c.name, c.handle, c.description, c.platform, c.url, c.avatar <> '', c.banner <> '',
           c.updated_at,
           EXISTS (SELECT 1 FROM creator_subs x WHERE x.creator_id = c.id AND x.account_id = ?),
           (SELECT count(*) FROM creator_subs x WHERE x.creator_id = c.id),
           ({visible}),
           coalesce((SELECT max(ci.upload_date) FROM creator_items ci WHERE ci.creator_id = c.id), '')
         FROM creators c WHERE 1=1 {extra} AND ({visible}) > 0
         ORDER BY c.name COLLATE NOCASE, c.id LIMIT 5000"
    );
    let row = |r: &Row<'_>| -> wms_db::rusqlite::Result<Creator> {
        Ok(Creator {
            id: r.get(0)?,
            library_id: r.get(1)?,
            name: r.get(2)?,
            handle: r.get(3)?,
            description: r.get(4)?,
            platform: r.get(5)?,
            url: r.get(6)?,
            has_avatar: r.get(7)?,
            has_banner: r.get(8)?,
            updated_at: r.get(9)?,
            subscribed: r.get(10)?,
            subscribers: r.get(11)?,
            videos: r.get(12)?,
            latest: r.get(13)?,
        })
    };
    Ok(c.prepare(&sql)?.query_map(params_from_iter(&args), row)?.collect::<Result<_, _>>()?)
}

fn one(c: &Connection, viewer: &Viewer, id: i64) -> Result<Creator, Error> {
    read(c, viewer, "AND c.id = ?", vec![Value::Integer(id)])?.into_iter().next().ok_or(Error::NotFound)
}

fn short(field: &str, text: &str, most: usize) -> Result<String, Error> {
    let text = text.trim();
    if text.chars().count() > most {
        return Err(Error::invalid(field, "That text is too long."));
    }
    Ok(text.to_owned())
}

impl Library {
    /// The creators with something the viewer may see.
    pub async fn creators(&self, viewer: &Viewer, query: CreatorQuery) -> Result<Vec<Creator>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let mut extra = String::new();
                let mut args = Vec::new();
                if let Some(library) = query.library {
                    let kind: Option<String> =
                        c.query_row("SELECT kind FROM libraries WHERE id = ?1", [library], |r| r.get(0)).optional()?;
                    if !viewer.limits.allows_library(library)
                        || !kind.is_some_and(|k| CREATOR_LIBRARIES.contains(&k.as_str()))
                    {
                        return Err(Error::NotFound);
                    }
                    extra.push_str(" AND c.library_id = ?");
                    args.push(Value::Integer(library));
                }
                if let Some(words) = query.search.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
                    extra.push_str(" AND c.name LIKE ? ESCAPE '\\'");
                    let like = words.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
                    args.push(Value::Text(format!("%{like}%")));
                }
                if query.subscribed {
                    extra.push_str(" AND c.id IN (SELECT creator_id FROM creator_subs WHERE account_id = ?)");
                    args.push(Value::Integer(viewer.account.id));
                }
                read(c, &viewer, &extra, args)
            })
            .await
    }

    /// One creator with something the viewer may see, and its playlists.
    pub async fn creator(&self, viewer: &Viewer, id: i64) -> Result<(Creator, Vec<CreatorPlaylist>), Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let found = one(c, &viewer, id)?;
                let (limits_sql, mut args) = items::limits(&viewer);
                args.insert(0, Value::Integer(id));
                let sql = format!(
                    "SELECT ci.playlist, count(*), max(i.id) FROM {FROM} JOIN creator_items ci ON ci.item_id = i.id
                     WHERE ci.creator_id = ? AND ci.playlist <> '' AND i.missing = 0 AND i.hidden = 0
                       AND ({limits_sql})
                     GROUP BY ci.playlist ORDER BY ci.playlist COLLATE NOCASE"
                );
                // The creator's id comes first in the statement, then the limits'.
                let lists = c
                    .prepare(&sql)?
                    .query_map(params_from_iter(&args), |r| {
                        Ok(CreatorPlaylist { name: r.get(0)?, count: r.get(1)?, cover_id: r.get(2)? })
                    })?
                    .collect::<Result<_, _>>()?;
                Ok((found, lists))
            })
            .await
    }

    /// Changes what a creator's page says. The caller has made sure the viewer runs the server.
    pub async fn update_creator(&self, viewer: &Viewer, id: i64, change: CreatorChange) -> Result<Creator, Error> {
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                let found = one(tx, &viewer, id)?;
                let name = short("name", change.name.as_deref().unwrap_or(&found.name), 200)?;
                if name.is_empty() {
                    return Err(Error::invalid("name", "A creator needs a name."));
                }
                let handle = short("handle", change.handle.as_deref().unwrap_or(&found.handle), 200)?;
                let description =
                    short("description", change.description.as_deref().unwrap_or(&found.description), 8000)?;
                let platform = short("platform", change.platform.as_deref().unwrap_or(&found.platform), 80)?;
                let url = short("url", change.url.as_deref().unwrap_or(&found.url), 2000)?;
                if !(url.is_empty() || url.starts_with("https://") || url.starts_with("http://")) {
                    return Err(Error::invalid("url", "A web address starts with http:// or https://."));
                }
                tx.execute(
                    "UPDATE creators SET name = ?2, handle = ?3, description = ?4, platform = ?5, url = ?6,
                       updated_at = ?7 WHERE id = ?1",
                    wms_db::rusqlite::params![id, name, handle, description, platform, url, now()],
                )?;
                // A video's studio is the creator it came from, so a new name goes onto all of them.
                if name != found.name {
                    tx.execute(
                        "UPDATE items SET studios = json_array(?2), updated_at = ?3
                         WHERE id IN (SELECT item_id FROM creator_items WHERE creator_id = ?1)",
                        wms_db::rusqlite::params![id, name, now()],
                    )?;
                }
                one(tx, &viewer, id)
            })
            .await
    }

    /// Follows a creator the viewer can see, or stops following.
    pub async fn subscribe(&self, viewer: &Viewer, id: i64, on: bool) -> Result<(), Error> {
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                one(tx, &viewer, id)?;
                if on {
                    tx.execute(
                        "INSERT OR IGNORE INTO creator_subs (account_id, creator_id, created_at) VALUES (?1, ?2, ?3)",
                        wms_db::rusqlite::params![viewer.account.id, id, now()],
                    )?;
                } else {
                    tx.execute(
                        "DELETE FROM creator_subs WHERE account_id = ?1 AND creator_id = ?2",
                        wms_db::rusqlite::params![viewer.account.id, id],
                    )?;
                }
                Ok(())
            })
            .await
    }

    /// Where a creator's `avatar` or `banner` picture is, if it has one and the viewer may see the creator.
    pub async fn creator_art(&self, viewer: &Viewer, id: i64, banner: bool) -> Result<Option<String>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                one(c, &viewer, id)?;
                let column = if banner { "banner" } else { "avatar" };
                let path: String =
                    c.query_row(&format!("SELECT {column} FROM creators WHERE id = ?1"), [id], |r| r.get(0))?;
                Ok((!path.is_empty()).then_some(path))
            })
            .await
    }
}
