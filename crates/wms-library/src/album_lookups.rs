// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Years and covers for albums that have none of their own, from MusicBrainz and the Cover Art Archive, while the
//! `musicbrainz` setting is on. What was found is kept, so a rescan asks nothing again; an album that wasn't found is
//! asked about again after 30 days.

use std::path::Path;
use std::time::Duration;

use wms_db::rusqlite::{OptionalExtension, params};
use wms_metadata::musicbrainz;
use wms_scan::music::group::album_folder;
use wms_scan::music::{album_cover, read_tags_file};

use crate::scan::store::{Pic, save_pictures};
use crate::{Error, Library, Online};

/// When a lookup that found nothing is made again.
const ASK_AGAIN_SECS: i64 = 30 * 24 * 3600;
/// The most albums looked at after one scan.
const MOST: i64 = 500;
/// MusicBrainz asks for no more than one request a second.
const PAUSE: Duration = Duration::from_millis(1100);
/// One round at a time, however many libraries are scanned.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Wanting {
    id: i64,
    title: String,
    artist: String,
}

/// The most songs of an album opened to look for a picture inside.
const SONGS_OPENED: usize = 12;

/// For each album of these songs (album and path, an album's together): the cover beside them, else the first song with
/// a picture inside.
fn covers_on_disk(songs: &[(i64, String)]) -> Vec<(i64, &'static str, String)> {
    songs
        .chunk_by(|a, b| a.0 == b.0)
        .filter_map(|album| {
            let first = Path::new(&album.first()?.1);
            if let Some(cover) = album_cover(&album_folder(first)) {
                return Some((album[0].0, "beside", cover.to_string_lossy().into_owned()));
            }
            let inside = album
                .iter()
                .take(SONGS_OPENED)
                .find(|(_, path)| read_tags_file(Path::new(path)).ok().flatten().is_some_and(|t| t.has_picture))?;
            Some((inside.0, "embedded", inside.1.clone()))
        })
        .collect()
}

struct Kept {
    found: bool,
    year: Option<u16>,
    picture: Option<String>,
    looked_at: i64,
}

impl Library {
    async fn musicbrainz_on(&self) -> Result<bool, Error> {
        let kept = self.core.stored(vec!["musicbrainz".to_owned()]).await?;
        Ok(kept.get("musicbrainz").is_none_or(|v| v != "0"))
    }

    /// The albums of a music library with no cover or no year, those not lately asked about in vain first.
    async fn albums_wanting(&self, library: i64) -> Result<Vec<Wanting>, Error> {
        let since = crate::now() - ASK_AGAIN_SECS;
        self.db
            .read(move |c| {
                let mut q = c.prepare(
                    "SELECT i.id, i.title, i.album_artist FROM items i JOIN libraries l ON l.id = i.library_id
                     WHERE i.library_id = ?1 AND l.kind = 'music' AND i.kind = 'album' AND i.missing = 0
                       AND i.album_artist IS NOT NULL AND lower(i.album_artist) != 'unknown artist'
                       AND lower(i.title) != 'unknown album'
                       AND (i.year IS NULL OR NOT EXISTS (SELECT 1 FROM item_pictures p
                            WHERE p.item_id = i.id AND p.role IN ('poster', 'cover')))
                       AND NOT EXISTS (SELECT 1 FROM album_lookups a
                            WHERE a.key = lower(i.album_artist) || char(10) || lower(i.title)
                              AND a.found = 0 AND a.looked_at > ?2)
                     ORDER BY i.id LIMIT ?3",
                )?;
                let rows = q.query_map(params![library, since, MOST], |r| {
                    Ok(Wanting { id: r.get(0)?, title: r.get(1)?, artist: r.get(2)? })
                })?;
                Ok::<_, Error>(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
    }

    async fn kept_album(&self, key: String) -> Result<Option<Kept>, Error> {
        self.db
            .read(move |c| {
                let row = c
                    .query_row("SELECT found, year, picture, looked_at FROM album_lookups WHERE key = ?1", [key], |r| {
                        Ok(Kept { found: r.get(0)?, year: r.get(1)?, picture: r.get(2)?, looked_at: r.get(3)? })
                    })
                    .optional()?;
                Ok::<_, Error>(row)
            })
            .await
    }

    /// Looks again for the cover of each album that has none, in its folder and then inside its songs: a scan reads
    /// only what changed, so art added since isn't otherwise seen. Returns how many albums were given one.
    pub async fn find_album_covers(&self, library: i64) -> Result<usize, Error> {
        let rows: Vec<(i64, String)> = self
            .db
            .read(move |c| {
                let mut q = c.prepare(
                    "SELECT a.id, m.path FROM (SELECT id FROM items a WHERE a.library_id = ?1 AND a.kind = 'album'
                        AND a.missing = 0 AND NOT EXISTS (SELECT 1 FROM item_pictures p
                          WHERE p.item_id = a.id AND p.role IN ('poster', 'cover'))
                        ORDER BY a.id LIMIT ?2) a
                     JOIN items t ON t.parent_id = a.id AND t.kind = 'track' AND t.missing = 0
                     JOIN media_files m ON m.item_id = t.id AND m.missing = 0
                     ORDER BY a.id, t.disc_number, t.number, t.id",
                )?;
                let rows = q.query_map(params![library, MOST], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok::<_, Error>(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await?;
        let found = tokio::task::spawn_blocking(move || covers_on_disk(&rows)).await.unwrap_or_default();
        let given = found.len();
        self.db
            .write(move |tx| {
                for (album, source, location) in found {
                    let pic = Pic { role: "cover", source, location };
                    save_pictures(tx, album, std::slice::from_ref(&pic))?;
                }
                Ok::<_, Error>(())
            })
            .await?;
        Ok(given)
    }

    /// Fills in what a music library's albums lack. Returns how many albums were given something.
    pub async fn look_up_albums(&self, library: i64, online: &Online) -> Result<usize, Error> {
        let _turn = TURN.lock().await;
        let mut filled = 0;
        for album in self.albums_wanting(library).await? {
            // Turned off while the round was going: stop at once.
            if !self.musicbrainz_on().await? {
                break;
            }
            let key = format!("{}\n{}", album.artist.to_lowercase(), album.title.to_lowercase());
            let kept = self.kept_album(key.clone()).await?;
            // A release with no cover is asked about again too: one may have been added since.
            let fresh = kept.filter(|k| k.picture.is_some() || crate::now() - k.looked_at < ASK_AGAIN_SECS);
            let kept = match fresh {
                Some(kept) => kept,
                None => {
                    let answer = musicbrainz::album(online.fetch.as_ref(), &album.artist, &album.title).await;
                    tokio::time::sleep(PAUSE).await;
                    // No answer: nothing is kept, and the rest of the round is left for another time.
                    let Ok(found) = answer else { break };
                    let picture = match found.as_ref().and_then(|a| musicbrainz::cover_address(&a.id)) {
                        Some(address) => online.keep_picture(&address).await,
                        None => None,
                    };
                    let new = Kept {
                        found: found.is_some(),
                        year: found.and_then(|a| a.year),
                        picture,
                        looked_at: crate::now(),
                    };
                    let (key, row) = (key, (new.found, new.year, new.picture.clone(), new.looked_at));
                    self.db
                        .write(move |tx| {
                            tx.execute(
                                "INSERT OR REPLACE INTO album_lookups (key, found, year, picture, looked_at)
                                 VALUES (?1, ?2, ?3, ?4, ?5)",
                                params![key, row.0, row.1, row.2, row.3],
                            )?;
                            Ok::<_, Error>(())
                        })
                        .await?;
                    new
                }
            };
            if !kept.found {
                continue;
            }
            let (id, year, picture) = (album.id, kept.year, kept.picture);
            let changed = self
                .db
                .write(move |tx| {
                    let mut changed = tx.execute(
                        "UPDATE items SET year = ?2 WHERE id = ?1 AND year IS NULL AND ?2 IS NOT NULL
                           AND NOT EXISTS (SELECT 1 FROM json_each(locks) WHERE value = 'year')",
                        params![id, year],
                    )?;
                    if let Some(picture) = picture {
                        changed += tx.execute(
                            "INSERT INTO item_pictures (item_id, role, source, location)
                             SELECT ?1, 'cover', 'musicbrainz', ?2 WHERE NOT EXISTS (SELECT 1 FROM item_pictures
                               WHERE item_id = ?1 AND role IN ('poster', 'cover'))",
                            params![id, picture],
                        )?;
                    }
                    Ok::<_, Error>(changed)
                })
                .await?;
            filled += usize::from(changed > 0);
        }
        Ok(filled)
    }
}
