// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where one title can be watched: the copies here and the services that have it in a region (BIM-314 to 317).

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, params};
use wms_metadata::listings::{OfferKind, WatchOffer, WatchOffers};
use wms_metadata::model::Source;

use super::Sources;
use crate::items::{self, ItemKind};
use crate::links::Link;
use crate::{Error, Library};

/// A title at TMDB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TmdbTitle {
    /// A show, else a film.
    pub show: bool,
    /// Its number there.
    pub id: String,
}

impl TmdbTitle {
    /// Whether it can be asked about.
    pub fn is_valid(&self) -> bool {
        (1..=10).contains(&self.id.len()) && self.id.bytes().all(|b| b.is_ascii_digit())
    }
}

/// A copy of a title in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    /// Its item.
    pub id: i64,
    /// What tells it from the others. May be empty.
    pub label: String,
    /// Its picture as people say it, such as 1080p. Empty when it isn't known.
    pub quality: &'static str,
    /// The bytes its files take.
    pub size: i64,
}

/// What this library has of a title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Here {
    /// The title: a film, or the show when an episode or a season was asked about.
    pub id: i64,
    /// Its name.
    pub title: String,
    /// The best picture of its copies.
    pub quality: &'static str,
    /// Its copies that the viewer may see. None for a show.
    pub copies: Vec<Copy>,
}

/// Why there are no offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoOffers {
    /// The owner hasn't turned listings on.
    Off,
    /// There is no key for the service that knows.
    NoKey,
    /// Which title it is isn't known.
    NotMatched,
    /// The service couldn't be asked. Another time it may answer.
    Unavailable,
}

/// Another source of where titles can be watched, asked after TMDB: see [`Sources::with_offers`].
pub trait OfferProvider: Send + Sync {
    /// A short id for logs.
    fn name(&self) -> &str;

    /// Where the title can be watched in a region of two capital letters. It keeps its own answers for as long as they
    /// are good.
    ///
    /// # Errors
    /// [`wms_metadata::Error`] when it can't say. The page goes on with what the others said.
    fn offers<'a>(
        &'a self,
        at: &'a TmdbTitle,
        region: &'a str,
    ) -> wms_metadata::fetch::BoxFuture<'a, wms_metadata::Result<WatchOffers>>;
}

fn order(kind: OfferKind) -> u8 {
    match kind {
        OfferKind::Stream => 0,
        OfferKind::Free => 1,
        OfferKind::Ads => 2,
        OfferKind::Rent => 3,
        OfferKind::Buy => 4,
    }
}

/// Where a title can be watched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watching {
    /// What is here.
    pub here: Option<Here>,
    /// The region asked about.
    pub region: String,
    /// The service's page about it.
    pub link: String,
    /// The offers: a subscription first, then free, with adverts, to rent and to buy, each as the service ranks them.
    pub offers: Vec<WatchOffer>,
    /// Why there are none.
    pub reason: Option<NoOffers>,
}

/// A picture's size as people say it.
pub fn quality(disc: Option<&str>, width: i64, height: i64) -> &'static str {
    match disc {
        _ if width >= 3200 || height >= 1800 => "4K",
        Some("bluray") => "Blu-ray",
        Some("dvd") => "DVD",
        _ if width >= 1700 || height >= 1000 => "1080p",
        _ if width >= 1200 || height >= 700 => "720p",
        _ if width > 0 || height > 0 => "SD",
        _ => "",
    }
}

fn rank(quality: &str) -> usize {
    ["", "SD", "DVD", "720p", "1080p", "Blu-ray", "4K"].iter().position(|q| *q == quality).unwrap_or(0)
}

/// The TMDB title an item is matched with, else the one its listings were found under.
fn title_of(c: &Connection, id: i64) -> Result<Option<TmdbTitle>, Error> {
    match super::store::load(c, id)?.state.provider {
        Some((Source::Tmdb, id)) => return Ok(Some(TmdbTitle { show: false, id })),
        Some((Source::TmdbTv, id)) => return Ok(Some(TmdbTitle { show: true, id })),
        _ => {}
    }
    Ok(c.query_row("SELECT tmdb_kind, tmdb_id FROM listing_checks WHERE item_id = ?1 AND tmdb_id != ''", [id], |r| {
        Ok(TmdbTitle { show: r.get::<_, String>(0)? == "tv", id: r.get(1)? })
    })
    .optional()?)
}

/// The film or show that an item is, or is a part or a version of.
fn whole(c: &Connection, id: i64) -> Result<i64, Error> {
    Ok(c.query_row(
        "WITH RECURSIVE up (id, parent, depth) AS (
           SELECT id, parent_id, 0 FROM items WHERE id = ?1
           UNION ALL SELECT i.id, i.parent_id, up.depth + 1 FROM items i JOIN up ON i.id = up.parent WHERE up.depth < 4)
         SELECT coalesce((SELECT main_id FROM item_links WHERE item_id = up.id AND link = 'version'), up.id)
         FROM up ORDER BY depth DESC LIMIT 1",
        [id],
        |r| r.get(0),
    )?)
}

impl Library {
    /// Where a title the viewer may see can be watched. An episode answers for its show, a version for its film.
    pub async fn watching(&self, viewer: &Viewer, id: i64, region: &str, s: &Sources) -> Result<Watching, Error> {
        let who = viewer.clone();
        let (main, at) = self
            .db
            .read(move |c| {
                items::get(c, &who, id)?;
                let main = whole(c, id)?;
                let title = items::get(c, &who, main)?;
                if !matches!(title.kind, ItemKind::Movie | ItemKind::Show) {
                    return Err(Error::NotFound);
                }
                let at = title_of(c, main)?;
                Ok((title, at))
            })
            .await?;
        let here = self.here(viewer, main).await?;
        self.offers(Some(here), at, region, s).await
    }

    /// Where a title that may not be here can be watched.
    pub async fn watching_elsewhere(
        &self,
        viewer: &Viewer,
        at: TmdbTitle,
        region: &str,
        s: &Sources,
    ) -> Result<Watching, Error> {
        if !at.is_valid() {
            return Err(Error::invalid("tmdbId", "A TMDB number is up to ten digits."));
        }
        let (who, wanted) = (viewer.clone(), at.clone());
        let found = self
            .db
            .read(move |c| {
                let kind = if wanted.show { "show" } else { "movie" };
                let mut q = c.prepare_cached(
                    "SELECT id FROM items WHERE kind = ?1 AND json_extract(ids, '$.tmdb') = ?2 AND missing = 0
                     ORDER BY id LIMIT 50",
                )?;
                let ids = q.query_map(params![kind, wanted.id], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
                Ok::<_, Error>(ids.into_iter().find_map(|id| items::get(c, &who, id).ok()))
            })
            .await?;
        let here = match found {
            Some(title) => Some(self.here(viewer, title).await?),
            None => None,
        };
        self.offers(here, Some(at), region, s).await
    }

    async fn here(&self, viewer: &Viewer, title: items::Item) -> Result<Here, Error> {
        let mut here = Here { id: title.id, title: title.title, quality: "", copies: Vec::new() };
        if title.kind == ItemKind::Show {
            return Ok(here);
        }
        let versions = self.attached_to(viewer, here.id, Some(Link::Version)).await?;
        let mut wanted = vec![(here.id, String::new())];
        wanted.extend(versions.into_iter().map(|v| (v.id, v.label)));
        here.copies = self
            .db
            .read(move |c| {
                let mut q = c.prepare_cached(
                    "SELECT coalesce(json_extract(extra, '$.width'), 0), coalesce(json_extract(extra, '$.height'), 0),
                       coalesce(json_extract(extra, '$.disc.format'), json_extract(extra, '$.discSource'), ''),
                       coalesce((SELECT sum(m.size) FROM media_files m WHERE m.item_id = i.id AND m.missing = 0), 0)
                     FROM items i WHERE id = ?1",
                )?;
                let mut copies = Vec::new();
                for (id, label) in wanted {
                    copies.push(q.query_row([id], |r| {
                        let disc: String = r.get(2)?;
                        let disc = ["dvd", "bluray"].into_iter().find(|d| disc.starts_with(d));
                        Ok(Copy { id, label, quality: quality(disc, r.get(0)?, r.get(1)?), size: r.get(3)? })
                    })?);
                }
                Ok::<_, Error>(copies)
            })
            .await?;
        here.quality = here.copies.iter().map(|c| c.quality).max_by_key(|q| rank(q)).unwrap_or("");
        Ok(here)
    }

    /// Asks the service, when the owner lets it be asked. What is here is answered however that goes.
    async fn offers(
        &self,
        here: Option<Here>,
        at: Option<TmdbTitle>,
        region: &str,
        s: &Sources,
    ) -> Result<Watching, Error> {
        let settings = self.listing_settings().await?;
        let asked = region.trim().to_ascii_uppercase();
        let region = if asked.is_empty() { settings.region } else { asked };
        if region.len() != 2 || !region.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(Error::invalid("region", "A region is two letters."));
        }
        let mut out = Watching { here, region: region.clone(), link: String::new(), offers: Vec::new(), reason: None };
        if !settings.on {
            out.reason = Some(NoOffers::Off);
            return Ok(out);
        }
        let Some(at) = at.filter(TmdbTitle::is_valid) else {
            out.reason = Some(NoOffers::NotMatched);
            return Ok(out);
        };
        let (mut answered, mut reason) = (false, None);
        let mut take = |name: &str, found: wms_metadata::Result<WatchOffers>| match found {
            Ok(found) => {
                // The page linked to is that of the first that knows.
                if !std::mem::replace(&mut answered, true) {
                    out.link = found.link;
                }
                for o in found.offers {
                    if !o.key.is_empty() && !out.offers.iter().any(|had| had.kind == o.kind && had.key == o.key) {
                        out.offers.push(o);
                    }
                }
            }
            Err(wms_metadata::Error::NotAvailable(_)) => {
                reason.get_or_insert(NoOffers::NoKey);
            }
            Err(wms_metadata::Error::NotFound) => reason = Some(NoOffers::NotMatched),
            Err(error) => {
                tracing::debug!(%error, provider = name, "where a title can be watched couldn't be asked");
                reason = Some(NoOffers::Unavailable);
            }
        };
        take("tmdb", s.meta.watch_offers(at.show, &at.id, &region).await);
        for p in &s.offers {
            take(p.name(), p.offers(&at, &region).await);
        }
        out.offers.sort_by_key(|o| (order(o.kind), o.priority));
        if !answered {
            out.reason = reason;
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_named_as_people_say_it() {
        for (disc, w, h, said) in [
            (None, 3840, 1600, "4K"),
            (Some("bluray"), 3840, 2160, "4K"),
            (Some("bluray"), 1920, 1080, "Blu-ray"),
            (Some("dvd"), 720, 576, "DVD"),
            (None, 1920, 800, "1080p"),
            (None, 1280, 536, "720p"),
            (None, 640, 480, "SD"),
            (None, 0, 0, ""),
        ] {
            assert_eq!(quality(disc, w, h), said, "{disc:?} {w}x{h}");
        }
        assert!(rank("4K") > rank("Blu-ray") && rank("SD") > rank(""));
    }
}
