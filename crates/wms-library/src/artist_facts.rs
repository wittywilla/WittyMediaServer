// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What is known online about artists, and their pictures. Looked up only when the owner turned it on
//! (`musicInfoOnline`), one name at a time, and kept: a lookup that found nothing is made again after 30 days.

use std::sync::Arc;

use wms_core::Viewer;
use wms_db::rusqlite::{OptionalExtension, params};
use wms_metadata::text::is_wiki_code;
use wms_metadata::{Fetch, Request, artists};
use wms_pictures::{ImageCache, store_fetched};

use crate::music_files::{PictureData, blocking, cached_picture};
use crate::{Error, Ffmpeg, Library};

/// When a lookup that found nothing is made again.
const ASK_AGAIN_SECS: i64 = 30 * 24 * 3600;
/// The longest a page waits for a lookup.
const WAIT: std::time::Duration = std::time::Duration::from_secs(20);
/// Names that stand for nobody in particular.
const NOBODY: [&str; 2] = ["unknown artist", "various artists"];
const AGENT: &str = "WittyMediaServer/0.10 (https://github.com/wittywilla/WittyMediaServer)";

/// How the library reaches the outside for artists and people, and where their pictures are kept.
#[derive(Clone)]
pub struct Online {
    /// The server's guarded fetch.
    pub fetch: Arc<dyn Fetch>,
    /// The image cache.
    pub images: ImageCache,
    /// Where Wikipedia's page summaries are asked.
    pub summary_url: String,
    /// Takes covers out of the songs this server can't read itself, when there is an FFmpeg.
    pub ffmpeg: Option<Ffmpeg>,
    /// One lookup at a time.
    one: Arc<tokio::sync::Mutex<()>>,
}

impl std::fmt::Debug for Online {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Online").finish_non_exhaustive()
    }
}

impl Online {
    /// Lookups through `fetch`, pictures kept in `images`.
    pub fn new(fetch: Arc<dyn Fetch>, images: ImageCache) -> Online {
        Online { fetch, images, summary_url: artists::SUMMARY_URL.to_owned(), ffmpeg: None, one: Arc::default() }
    }

    /// The picture at a web address, fetched and kept: its cache reference.
    pub(crate) async fn keep_picture(&self, address: &str) -> Option<String> {
        wms_pictures::web_address(address).ok()?;
        let request = Request::get(address)
            .header("User-Agent", AGENT)
            .limits(wms_metadata::limits::PICTURE)
            .max_bytes(artists::MAX_PICTURE);
        let answer = self.fetch.fetch(request).await.ok().filter(|a| a.status == 200)?;
        let images = self.images.clone();
        tokio::task::spawn_blocking(move || store_fetched(&images, &answer.body, false).ok().map(|p| p.reference))
            .await
            .ok()
            .flatten()
    }
}

/// What is kept about an artist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistFacts {
    /// The article's title.
    pub title: String,
    /// Its opening.
    pub bio: String,
    /// Its address, to credit it.
    pub url: String,
}

#[derive(Debug, Clone)]
struct Kept {
    found: bool,
    facts: ArtistFacts,
    picture: Option<String>,
    looked_at: i64,
}

impl Kept {
    fn old(&self) -> bool {
        !self.found && crate::now() - self.looked_at >= ASK_AGAIN_SECS
    }
}

impl Library {
    async fn kept_facts(&self, key: String) -> Result<Option<Kept>, Error> {
        self.db
            .read(move |c| {
                let row = c
                    .query_row(
                        "SELECT found, title, bio, url, picture, looked_at FROM artist_facts WHERE key = ?1",
                        [key],
                        |r| {
                            Ok(Kept {
                                found: r.get(0)?,
                                facts: ArtistFacts { title: r.get(1)?, bio: r.get(2)?, url: r.get(3)? },
                                picture: r.get(4)?,
                                looked_at: r.get(5)?,
                            })
                        },
                    )
                    .optional()?;
                // A biography kept with wiki code in it is asked for again.
                Ok::<_, Error>(row.filter(|k| !is_wiki_code(&k.facts.bio)))
            })
            .await
    }

    async fn music_info_online(&self) -> bool {
        self.core.settings().await.is_ok_and(|s| s.music_info_online)
    }

    /// What is kept about a name, looked up first when that's turned on and nothing recent is kept. A lookup that
    /// fails keeps nothing, so it is tried again.
    async fn facts_of(&self, name: &str, online: &Online) -> Result<Option<Kept>, Error> {
        let key = name.trim().to_lowercase();
        if key.is_empty() || NOBODY.contains(&key.as_str()) {
            return Ok(None);
        }
        let kept = self.kept_facts(key.clone()).await?;
        if kept.as_ref().is_some_and(|k| !k.old()) || !self.music_info_online().await {
            return Ok(kept);
        }
        let _one = online.one.lock().await;
        // Someone else may have asked while this waited.
        let kept = self.kept_facts(key.clone()).await?;
        if kept.as_ref().is_some_and(|k| !k.old()) {
            return Ok(kept);
        }
        let Ok(article) = artists::artist_article(online.fetch.as_ref(), &online.summary_url, name).await else {
            return Ok(kept);
        };
        let picture = match article.as_ref().and_then(|a| a.picture.as_deref()) {
            Some(address) => online.keep_picture(address).await,
            None => None,
        };
        let found = article.is_some();
        let facts = article.map_or_else(
            || ArtistFacts { title: String::new(), bio: String::new(), url: String::new() },
            |a| ArtistFacts { title: a.title, bio: a.bio, url: a.url },
        );
        let new = Kept { found, facts, picture, looked_at: crate::now() };
        let row = new.clone();
        self.db
            .write(move |tx| {
                tx.execute(
                    "INSERT OR REPLACE INTO artist_facts (key, found, title, bio, url, picture, looked_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![key, row.found, row.facts.title, row.facts.bio, row.facts.url, row.picture, row.looked_at],
                )?;
                Ok::<_, Error>(())
            })
            .await?;
        Ok(Some(new))
    }

    /// What is known online about an artist the viewer may see: looked up and kept the first time, when the owner has
    /// turned that on. The page doesn't wait long for it.
    pub async fn artist_facts(
        &self,
        viewer: &Viewer,
        artist: i64,
        online: &Online,
    ) -> Result<Option<ArtistFacts>, Error> {
        let name = self.artist_places(viewer, artist).await?.name;
        let (library, online) = (self.clone(), online.clone());
        // Spawned, so a slow answer is still kept for the next visit.
        let looking = tokio::spawn(async move { library.facts_of(&name, &online).await });
        let kept = match tokio::time::timeout(WAIT, looking).await {
            Ok(Ok(kept)) => kept?,
            _ => None,
        };
        Ok(kept.filter(|k| k.found).map(|k| k.facts))
    }

    /// An artist's picture: the one an administrator chose, else one in their folder, else the one found online and kept, else a cover of theirs.
    pub async fn artist_picture(&self, viewer: &Viewer, artist: i64, online: &Online) -> Result<PictureData, Error> {
        let places = self.artist_places(viewer, artist).await?;
        let kept = self.kept_facts(places.name.trim().to_lowercase()).await?;
        let (images, picture) = (online.images.clone(), kept.as_ref().and_then(|k| k.picture.clone()));
        let ffmpeg = online.ffmpeg.clone();
        if kept.as_ref().is_none_or(Kept::old) {
            // For next time: this picture doesn't wait on the internet.
            let (library, online, name) = (self.clone(), online.clone(), places.name.clone());
            tokio::spawn(async move {
                if let Err(error) = library.facts_of(&name, &online).await {
                    tracing::warn!(%error, "an artist couldn't be looked up");
                }
            });
        }
        blocking(move || {
            places
                .chosen_picture(&images)
                .or_else(|| places.folder_picture())
                .or_else(|| picture.and_then(|p| cached_picture(&images, &p)))
                .or_else(|| places.cover(&images, ffmpeg.as_ref()))
                .ok_or(Error::NotFound)
        })
        .await
    }
}
