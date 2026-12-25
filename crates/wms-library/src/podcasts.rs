// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Podcasts the server follows: their feeds, and the episodes of them. An episode is a song of the podcast's album. It
//! plays from where its maker keeps it, through the server, until its file is kept on the server's own disk.

mod feed;

use std::collections::HashSet;

use serde_json::json;
use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, Row, params};
use wms_media::MediaInfo;
use wms_scan::music::tags::{Advisory, TrackTags};

pub use feed::{FeedEpisode, PodcastFeed, read as read_feed};

use crate::events::{ChangedItem, ItemChange};
use crate::scan::{
    music::containers,
    store::{self, Draft, Run},
};
use crate::{Error, Library, ScanMode, for_modules::take_out};

/// The most episodes of one podcast kept on the disk.
pub const MOST_KEPT: i64 = 50;
/// The most podcasts one library follows.
const MOST_FOLLOWED: i64 = 1000;
/// How long a feed is left alone after it was looked at, in seconds.
const REST: i64 = 2 * 60 * 60;

/// A podcast the server follows, as administrators see it.
#[derive(Debug, Clone, PartialEq)]
pub struct Podcast {
    /// Its number.
    pub id: i64,
    /// The library it is in.
    pub library: i64,
    /// Its feed. It can be a password in itself.
    pub url: String,
    /// Its name.
    pub title: String,
    /// Who makes it.
    pub author: String,
    /// What it is about.
    pub description: String,
    /// How many of its newest episodes are kept on the disk.
    pub keep: i64,
    /// What the feed said of its version.
    pub etag: String,
    /// When the feed said it was last changed.
    pub modified: String,
    /// When it was last looked at, in seconds since 1970. 0: never.
    pub checked_at: i64,
    /// Why the last look failed, in words. Empty: it worked.
    pub failed: String,
    /// How many episodes there are, and how many of them are on the disk.
    pub episodes: i64,
    /// Those on the disk.
    pub kept: i64,
    /// Its album in the library, which has its picture. None: it has no episode yet.
    pub album: Option<i64>,
}

/// Where an episode comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpisodeSource {
    /// The episode.
    pub item: i64,
    /// The address of its sound.
    pub url: String,
    /// What its feed says the sound is.
    pub mime: String,
    /// How many bytes its feed says it has. 0: unknown.
    pub size: i64,
    /// How long it is, when known.
    pub runtime_ms: Option<i64>,
}

/// An episode in the list an administrator keeps them from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodcastEpisode {
    /// The episode.
    pub item: i64,
    /// Its name.
    pub title: String,
    /// The day it came out, as 2026-12-25.
    pub released: Option<String>,
    /// How long it is.
    pub runtime_ms: Option<i64>,
    /// Whether it is on the server's disk.
    pub kept: bool,
}

const COLUMNS: &str = "p.id, p.library_id, p.url, p.title, p.author, p.description, p.keep, p.etag, p.modified,
    p.checked_at, p.failed, (SELECT count(*) FROM podcast_episodes e WHERE e.podcast_id = p.id),
    (SELECT count(*) FROM podcast_episodes e JOIN media_files m ON m.item_id = e.item_id WHERE e.podcast_id = p.id),
    (SELECT i.parent_id FROM podcast_episodes e JOIN items i ON i.id = e.item_id WHERE e.podcast_id = p.id LIMIT 1)";

fn podcast(r: &Row<'_>) -> Result<Podcast, wms_db::rusqlite::Error> {
    Ok(Podcast {
        id: r.get(0)?,
        library: r.get(1)?,
        url: r.get(2)?,
        title: r.get(3)?,
        author: r.get(4)?,
        description: r.get(5)?,
        keep: r.get(6)?,
        etag: r.get(7)?,
        modified: r.get(8)?,
        checked_at: r.get(9)?,
        failed: r.get(10)?,
        episodes: r.get(11)?,
        kept: r.get(12)?,
        album: r.get(13)?,
    })
}

fn one(c: &Connection, id: i64) -> Result<Podcast, Error> {
    let sql = format!("SELECT {COLUMNS} FROM podcasts p WHERE p.id = ?1");
    c.prepare_cached(&sql)?.query_row([id], podcast).optional()?.ok_or(Error::NotFound)
}

fn admin(viewer: &Viewer) -> Result<(), Error> {
    if viewer.is_admin() {
        Ok(())
    } else {
        Err(Error::Core(wms_core::Error::NotAllowed("Only an administrator can do that.")))
    }
}

fn source(r: &Row<'_>) -> Result<EpisodeSource, wms_db::rusqlite::Error> {
    Ok(EpisodeSource { item: r.get(0)?, url: r.get(1)?, mime: r.get(2)?, size: r.get(3)?, runtime_ms: r.get(4)? })
}

/// Puts the episodes a feed has and the library doesn't yet. Those there stay as they are, whatever the feed now says.
fn put(tx: &Connection, p: &Podcast, feed: &PodcastFeed, picture: Option<&str>, now: i64) -> Result<Vec<i64>, Error> {
    let known: HashSet<String> = tx
        .prepare_cached(
            "SELECT i.key FROM podcast_episodes e JOIN items i ON i.id = e.item_id WHERE i.library_id = ?1",
        )?
        .query_map([p.library], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    // The words that tell two podcasts' episodes apart are their maker's; the feed's own number keeps them so.
    let key = |e: &FeedEpisode| format!("podcast:{}\n{}", p.id, e.guid);
    let mut told = known.clone();
    let new: Vec<&FeedEpisode> = feed.episodes.iter().filter(|e| told.insert(key(e))).collect();
    if new.is_empty() {
        return Ok(Vec::new());
    }
    let run = Run { token: 0, mode: ScanMode::Changes, since: now, resumed: false, queued: false };
    let by = if p.author.is_empty() { &p.title } else { &p.author };
    let tags =
        TrackTags { album: p.title.clone(), artist: by.clone(), album_artist: by.clone(), ..TrackTags::default() };
    let (artist, mut album) = containers(wms_scan::names::LibraryKind::Podcasts, &tags, None, None);
    album.pictures = None;
    let artist = store::save(tx, p.library, &artist, &run, now)?;
    album.parent = Some(artist.id);
    let album = store::save(tx, p.library, &album, &run, now)?;
    tx.execute(
        "UPDATE items SET overview = ?2, updated_at = ?3 WHERE id = ?1
           AND NOT EXISTS (SELECT 1 FROM json_each(locks) WHERE value = 'overview')",
        params![album.id, p.description, now],
    )?;
    if let Some(picture) = picture {
        for id in [artist.id, album.id] {
            tx.execute(
                "INSERT INTO item_pictures (item_id, role, source, location) SELECT ?1, 'cover', 'podcast', ?2
                 WHERE NOT EXISTS (SELECT 1 FROM item_pictures WHERE item_id = ?1 AND role = 'cover')",
                params![id, picture],
            )?;
        }
    }
    let rating = Advisory::Explicit;
    let age = wms_core::ratings::age_for(rating.rating(), None).map_or(i64::from(rating.age()), i64::from);
    let mut added = Vec::with_capacity(new.len() + 2);
    for e in new {
        let mut d = Draft::new("track", key(e), e.title.clone());
        d.parent = Some(album.id);
        d.number = e.number;
        d.disc_number = e.season;
        d.year = e.released.as_deref().and_then(|r| r.get(..4)).and_then(|y| y.parse().ok());
        d.artist = Some(by.clone());
        d.album_artist = Some(by.clone());
        d.album = Some(p.title.clone());
        d.runtime_ms = e.runtime_ms;
        if e.explicit {
            d.content_rating = Some(rating.rating().to_owned());
            d.min_age = Some(age);
        }
        // A scan leaves it alone: there is no file of it to be found.
        d.extra.insert("heldEntry".into(), json!(1));
        let saved = store::save(tx, p.library, &d, &run, now)?;
        tx.execute(
            "UPDATE items SET released = ?2, overview = ?3 WHERE id = ?1",
            params![saved.id, e.released, e.overview],
        )?;
        crate::search::index(tx, saved.id)?;
        tx.execute(
            "INSERT OR REPLACE INTO podcast_episodes (item_id, podcast_id, url, mime, size) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![saved.id, p.id, e.url, e.mime, e.size],
        )?;
        added.push(saved.id);
    }
    // What a podcast is comes from its feed: nothing is looked up under its name.
    added.extend([artist.id, album.id]);
    tx.execute(
        "UPDATE items SET describe = 0, missing = 0, match_state = 'manual'
         WHERE id IN (SELECT value FROM json_each(?1))",
        [json!(added).to_string()],
    )?;
    added.truncate(added.len() - 2);
    Ok(added)
}

impl Library {
    /// The podcasts followed in a library, by name; for administrators.
    pub async fn podcasts(&self, viewer: &Viewer, library: i64) -> Result<Vec<Podcast>, Error> {
        admin(viewer)?;
        let sql = format!("SELECT {COLUMNS} FROM podcasts p WHERE p.library_id = ?1 ORDER BY p.title COLLATE NOCASE");
        let read = move |c: &Connection| -> Result<_, Error> {
            Ok(c.prepare_cached(&sql)?.query_map([library], podcast)?.collect::<Result<_, _>>()?)
        };
        self.db.read(read).await
    }

    /// One podcast, for administrators.
    pub async fn podcast(&self, viewer: &Viewer, id: i64) -> Result<Podcast, Error> {
        admin(viewer)?;
        self.db.read(move |c| one(c, id)).await
    }

    /// Follows a podcast from now on, with what its feed says. An administrator's to do, in a library of podcasts.
    pub async fn follow_podcast(
        &self,
        viewer: &Viewer,
        library: i64,
        url: String,
        title: String,
        author: String,
        keep: i64,
    ) -> Result<Podcast, Error> {
        admin(viewer)?;
        let now = crate::now();
        let write = move |tx: &Connection| -> Result<Podcast, Error> {
            let kind: Option<String> =
                tx.query_row("SELECT kind FROM libraries WHERE id = ?1", [library], |r| r.get(0)).optional()?;
            match kind.as_deref() {
                None => return Err(Error::NotFound),
                Some("podcasts") => {}
                Some(_) => return Err(Error::Conflict("Only a library of podcasts can follow one.".into())),
            }
            let count: i64 =
                tx.query_row("SELECT count(*) FROM podcasts WHERE library_id = ?1", [library], |r| r.get(0))?;
            if count >= MOST_FOLLOWED {
                return Err(Error::Conflict("This library follows as many podcasts as it can.".into()));
            }
            let there = "SELECT 1 FROM podcasts WHERE library_id = ?1 AND url = ?2";
            if tx.prepare_cached(there)?.exists(params![library, url])? {
                return Err(Error::invalid("url", "You already follow this podcast."));
            }
            tx.execute(
                "INSERT INTO podcasts (library_id, url, title, author, keep, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![library, url, title, author, keep.clamp(0, MOST_KEPT), now],
            )?;
            one(tx, tx.last_insert_rowid())
        };
        let made = self.db.write(move |tx| write(tx)).await?;
        self.core.library_changed(library);
        Ok(made)
    }

    /// Sets how many of a podcast's newest episodes are kept on the disk; for administrators.
    pub async fn keep_of_podcast(&self, viewer: &Viewer, id: i64, keep: i64) -> Result<Podcast, Error> {
        admin(viewer)?;
        if !(0..=MOST_KEPT).contains(&keep) {
            return Err(Error::invalid("keep", "Keep between 0 and 50 episodes."));
        }
        let write = move |tx: &Connection| -> Result<Podcast, Error> {
            tx.execute("UPDATE podcasts SET keep = ?2 WHERE id = ?1", [id, keep])?;
            one(tx, id)
        };
        self.db.write(move |tx| write(tx)).await
    }

    /// Stops following a podcast. Its episodes on the disk stay in the library, the others go.
    pub async fn unfollow_podcast(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        admin(viewer)?;
        let write = move |tx: &Connection| -> Result<(i64, Vec<i64>), Error> {
            let library = one(tx, id)?.library;
            let gone: Vec<(i64, Option<i64>)> = tx
                .prepare_cached(
                    "SELECT e.item_id, i.parent_id FROM podcast_episodes e JOIN items i ON i.id = e.item_id
                     WHERE e.podcast_id = ?1
                       AND NOT EXISTS (SELECT 1 FROM media_files m WHERE m.item_id = e.item_id)",
                )?
                .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            let mut ids: Vec<i64> = gone.iter().map(|g| g.0).collect();
            take_out(tx, &ids)?;
            // Then the album, and its maker, when nothing is left in them.
            let mut holders: HashSet<i64> = gone.iter().filter_map(|g| g.1).collect();
            for _ in 0..2 {
                let mut above = HashSet::new();
                for holder in holders {
                    let left = "SELECT 1 FROM items WHERE parent_id = ?1";
                    if tx.prepare_cached(left)?.exists([holder])? {
                        continue;
                    }
                    let parent = tx
                        .query_row("SELECT parent_id FROM items WHERE id = ?1", [holder], |r| {
                            r.get::<_, Option<i64>>(0)
                        })
                        .optional()?;
                    above.extend(parent.flatten());
                    take_out(tx, &[holder])?;
                    ids.push(holder);
                }
                holders = above;
            }
            tx.execute("DELETE FROM podcasts WHERE id = ?1", [id])?;
            Ok((library, ids))
        };
        let (library, gone) = self.db.write(move |tx| write(tx)).await?;
        self.core.library_changed(library);
        let gone = gone.into_iter().map(|i| ChangedItem { id: i.to_string(), kind: "track".into() }).collect();
        self.emit_known(library, ItemChange::Removed, gone);
        self.removed.notify_one();
        Ok(())
    }

    /// The podcasts whose feeds are due a look, the longest unseen first.
    pub async fn podcasts_due(&self) -> Result<Vec<Podcast>, Error> {
        let before = crate::now() - REST;
        let sql = format!("SELECT {COLUMNS} FROM podcasts p WHERE p.checked_at <= ?1 ORDER BY p.checked_at");
        let read = move |c: &Connection| -> Result<_, Error> {
            Ok(c.prepare_cached(&sql)?.query_map([before], podcast)?.collect::<Result<_, _>>()?)
        };
        self.db.read(read).await
    }

    /// Notes that a feed was looked at and what came of it: nothing new, or why it failed.
    pub async fn podcast_looked_at(&self, id: i64, failed: String) -> Result<(), Error> {
        let now = crate::now();
        let write = move |tx: &Connection| -> Result<(), Error> {
            let sql = "UPDATE podcasts SET checked_at = ?2, failed = ?3 WHERE id = ?1";
            tx.execute(sql, params![id, now, failed])?;
            Ok(())
        };
        self.db.write(move |tx| write(tx)).await
    }

    /// Puts a feed's new episodes in the library, and says which they are. `picture` is the podcast's, in the picture
    /// cache; `version` is the feed's own mark and date, sent back with the next look.
    pub async fn take_feed(
        &self,
        id: i64,
        feed: PodcastFeed,
        picture: Option<String>,
        (etag, modified): (String, String),
    ) -> Result<Vec<i64>, Error> {
        let now = crate::now();
        let write = move |tx: &Connection| -> Result<(i64, Vec<i64>), Error> {
            tx.execute(
                "UPDATE podcasts SET author = ?2, description = ?3, etag = ?4, modified = ?5, checked_at = ?6, failed = ''
                 WHERE id = ?1",
                params![id, feed.author, feed.description, etag, modified, now],
            )?;
            let p = one(tx, id)?;
            Ok((p.library, put(tx, &p, &feed, picture.as_deref(), now)?))
        };
        let (library, added) = self.db.write(move |tx| write(tx)).await?;
        if !added.is_empty() {
            self.core.library_changed(library);
            let all = added.iter().map(|i| ChangedItem { id: i.to_string(), kind: "track".into() }).collect();
            self.emit_known(library, ItemChange::Added, all);
        }
        Ok(added)
    }

    /// The newest episodes of a podcast, for administrators.
    pub async fn podcast_episodes(&self, viewer: &Viewer, id: i64, most: i64) -> Result<Vec<PodcastEpisode>, Error> {
        admin(viewer)?;
        let read = move |c: &Connection| -> Result<_, Error> {
            let sql = "SELECT i.id, i.title, i.released, i.runtime_ms,
                         EXISTS (SELECT 1 FROM media_files m WHERE m.item_id = i.id)
                       FROM podcast_episodes e JOIN items i ON i.id = e.item_id WHERE e.podcast_id = ?1
                       ORDER BY i.released DESC, i.id DESC LIMIT ?2";
            let row = |r: &Row<'_>| {
                Ok(PodcastEpisode {
                    item: r.get(0)?,
                    title: r.get(1)?,
                    released: r.get(2)?,
                    runtime_ms: r.get(3)?,
                    kept: r.get(4)?,
                })
            };
            Ok(c.prepare_cached(sql)?.query_map([id, most], row)?.collect::<Result<_, _>>()?)
        };
        self.db.read(read).await
    }

    /// The files of episodes that are on the disk, by where they are.
    pub async fn episode_files(&self) -> Result<HashSet<String>, Error> {
        let read = |c: &Connection| -> Result<_, Error> {
            let sql = "SELECT m.path FROM media_files m JOIN podcast_episodes e ON e.item_id = m.item_id";
            Ok(c.prepare_cached(sql)?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
        };
        self.db.read(read).await
    }

    /// Whether a podcast's album still lacks its picture.
    pub async fn podcast_lacks_picture(&self, id: i64) -> Result<bool, Error> {
        let read = move |c: &Connection| -> Result<bool, Error> {
            let sql = "SELECT 1 FROM podcast_episodes e JOIN items i ON i.id = e.item_id
                         JOIN item_pictures p ON p.item_id = i.parent_id AND p.role = 'cover' WHERE e.podcast_id = ?1";
            Ok(!c.prepare_cached(sql)?.exists([id])?)
        };
        self.db.read(read).await
    }

    /// Where an episode comes from. The caller made sure the person may see it. None: it is no podcast's episode.
    pub async fn episode_source(&self, item: i64) -> Result<Option<EpisodeSource>, Error> {
        let read = move |c: &Connection| -> Result<_, Error> {
            let sql = "SELECT e.item_id, e.url, e.mime, e.size, i.runtime_ms FROM podcast_episodes e
                       JOIN items i ON i.id = e.item_id WHERE e.item_id = ?1";
            Ok(c.prepare_cached(sql)?.query_row([item], source).optional()?)
        };
        self.db.read(read).await
    }

    /// The newest episodes of a podcast that should be on the disk and aren't, the newest first; and the files of those
    /// that needn't be any more.
    pub async fn podcast_files_due(&self, id: i64) -> Result<(Vec<EpisodeSource>, Vec<(i64, String)>), Error> {
        let read = move |c: &Connection| -> Result<_, Error> {
            let keep = one(c, id)?.keep;
            let newest = "SELECT e.item_id FROM podcast_episodes e JOIN items i ON i.id = e.item_id
                          WHERE e.podcast_id = ?1 ORDER BY i.released DESC, i.id DESC LIMIT ?2";
            let wanted = format!(
                "SELECT e.item_id, e.url, e.mime, e.size, i.runtime_ms FROM podcast_episodes e
                 JOIN items i ON i.id = e.item_id WHERE e.item_id IN ({newest})
                   AND NOT EXISTS (SELECT 1 FROM media_files m WHERE m.item_id = e.item_id)
                 ORDER BY i.released DESC, i.id DESC"
            );
            let wanted = c.prepare_cached(&wanted)?.query_map([id, keep], source)?.collect::<Result<_, _>>()?;
            // One that somebody asked for, or is part way through, stays.
            let spare = format!(
                "SELECT m.item_id, m.path FROM media_files m JOIN podcast_episodes e ON e.item_id = m.item_id
                 WHERE e.podcast_id = ?1 AND e.by_hand = 0 AND e.item_id NOT IN ({newest})
                   AND NOT EXISTS (SELECT 1 FROM progress g WHERE g.item_id = e.item_id AND g.watched = 0
                                     AND g.position_ms > 0)"
            );
            let spare = c
                .prepare_cached(&spare)?
                .query_map([id, keep], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            Ok((wanted, spare))
        };
        self.db.read(read).await
    }

    /// Notes that an episode's file is on the disk now.
    pub async fn episode_kept(
        &self,
        item: i64,
        path: String,
        size: i64,
        modified: i64,
        info: Option<MediaInfo>,
        by_hand: bool,
    ) -> Result<(), Error> {
        let now = crate::now();
        let write = move |tx: &Connection| -> Result<i64, Error> {
            let library =
                tx.query_row("SELECT library_id FROM items WHERE id = ?1", [item], |r| r.get(0)).optional()?;
            let library = library.ok_or(Error::NotFound)?;
            let runtime = info.as_ref().and_then(|i| i.duration_ms);
            let probe = info.and_then(|i| serde_json::to_string(&i).ok());
            tx.execute("DELETE FROM media_files WHERE item_id = ?1 OR path = ?2", params![item, path])?;
            tx.execute(
                "INSERT INTO media_files (item_id, part, path, size, modified, probe, read_at)
                 VALUES (?1, 0, ?2, ?3, ?4, ?5, ?6)",
                params![item, path, size, modified, probe, now],
            )?;
            tx.execute(
                "UPDATE items SET runtime_ms = coalesce(?2, runtime_ms), missing = 0, updated_at = ?3 WHERE id = ?1",
                params![item, runtime, now],
            )?;
            tx.execute(
                "UPDATE podcast_episodes SET by_hand = max(by_hand, ?2) WHERE item_id = ?1",
                [item, i64::from(by_hand)],
            )?;
            Ok(library)
        };
        let library = self.db.write(move |tx| write(tx)).await?;
        self.items_changed(library, &[item]).await;
        Ok(())
    }

    /// Notes that an episode's file isn't on the disk any more: it plays from its maker's again. One nobody follows the
    /// podcast of goes on playing from there too.
    pub async fn episode_let_go(&self, item: i64) -> Result<(), Error> {
        let write = move |tx: &Connection| -> Result<Option<i64>, Error> {
            let sql = "SELECT i.library_id FROM podcast_episodes e JOIN items i ON i.id = e.item_id WHERE i.id = ?1";
            let library = tx.query_row(sql, [item], |r| r.get(0)).optional()?;
            if library.is_some() {
                tx.execute("DELETE FROM media_files WHERE item_id = ?1", [item])?;
                tx.execute("UPDATE podcast_episodes SET by_hand = 0 WHERE item_id = ?1", [item])?;
                tx.execute("UPDATE items SET missing = 0 WHERE id = ?1", [item])?;
            }
            Ok(library)
        };
        if let Some(library) = self.db.write(move |tx| write(tx)).await? {
            self.items_changed(library, &[item]).await;
        }
        Ok(())
    }
}
