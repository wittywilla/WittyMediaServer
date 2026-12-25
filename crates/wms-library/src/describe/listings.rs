// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Streaming listings (LIB-128): which titles on this server a streaming service lists, so a person can find what they
//! have that the service also has. Off until the owner has read and accepted the disclosures. The data is TMDB's
//! watch-provider lists by region; nothing plays from those services.

use serde::Serialize;
use wms_db::rusqlite::{OptionalExtension, params};
use wms_metadata::listings::{ACKNOWLEDGEMENTS, LISTING_MAX_AGE, LISTINGS_VERSION, ListingsError, validate_request};
use wms_metadata::merge::TitleKind;

use super::Sources;
use super::run::read_inputs;
use crate::{Error, Library, now};

/// The credit the data's provider asks for wherever the offers are shown.
pub const WATCH_CREDIT: &str = "Where to watch comes from JustWatch, by way of TMDB.";

/// The listings switch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListingSettings {
    /// Whether listings are used.
    pub on: bool,
    /// The region, two letters.
    pub region: String,
    /// The version of the statements the owner accepted ("" for none).
    pub accepted: String,
    /// When they accepted them, in seconds since 1970.
    pub accepted_at: Option<i64>,
    /// The statements to accept.
    pub statements: Vec<&'static str>,
}

/// What a title's where-to-watch is looked up by.
#[derive(Debug, Clone, PartialEq)]
pub struct ListingTarget {
    /// Whether it is a show (else a film).
    pub show: bool,
    /// Its name.
    pub title: String,
    /// Its year.
    pub year: Option<i32>,
    /// Where it is matched, when it is.
    pub provider: Option<(wms_metadata::Source, String)>,
    /// Whether the owner said it has no match.
    pub no_match: bool,
    /// The region the answer is for.
    pub region: String,
}

/// A service and how many titles here it lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListedService {
    /// The service's key.
    pub key: String,
    /// Its name.
    pub name: String,
    /// How many titles of the library it lists.
    pub titles: i64,
}

fn kv(c: &wms_db::rusqlite::Connection, key: &str) -> Option<String> {
    c.query_row("SELECT value FROM describe_kv WHERE key = ?1", [key], |r| r.get(0)).optional().ok().flatten()
}

fn set_kv(c: &wms_db::rusqlite::Connection, key: &str, value: &str) -> Result<(), Error> {
    c.execute(
        "INSERT INTO describe_kv (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
        params![key, value],
    )?;
    Ok(())
}

/// Whether listings are used.
pub(crate) fn listings_on(c: &wms_db::rusqlite::Connection) -> bool {
    kv(c, "listingsOn").as_deref() == Some("1")
}

fn read_settings(c: &wms_db::rusqlite::Connection) -> ListingSettings {
    ListingSettings {
        on: listings_on(c),
        region: kv(c, "listingsRegion").unwrap_or_else(|| "US".into()),
        accepted: kv(c, "listingsAccepted").unwrap_or_default(),
        accepted_at: kv(c, "listingsAcceptedAt").and_then(|t| t.parse().ok()),
        statements: ACKNOWLEDGEMENTS.to_vec(),
    }
}

impl Library {
    /// What a film or show the viewer may see is looked up by for where to watch. Nothing for another kind of title, or
    /// when listings are off.
    pub async fn listing_target(&self, viewer: &wms_core::Viewer, item: i64) -> Result<Option<ListingTarget>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let found = crate::items::get(c, &viewer, item)?;
                if !matches!(found.kind, crate::items::ItemKind::Movie | crate::items::ItemKind::Show) {
                    return Ok(None);
                }
                let st = read_settings(c);
                if !st.on {
                    return Ok(None);
                }
                let inp = read_inputs(c, item)?;
                let t = &inp.title.state;
                Ok(Some(ListingTarget {
                    show: t.kind == TitleKind::Show,
                    title: t.field("title").into(),
                    year: t.field("year").parse().ok(),
                    provider: t.provider.clone(),
                    no_match: t.meta.match_state == wms_metadata::merge::MatchState::None,
                    region: st.region,
                }))
            })
            .await
    }

    /// The listings switch as it is.
    pub async fn listing_settings(&self) -> Result<ListingSettings, Error> {
        Box::pin(self.db.read(|c| Ok::<_, Error>(read_settings(c)))).await
    }

    /// Turns listings on or off, or changes the region. Turning them on needs every statement accepted (once) and a
    /// TMDB key; changing the region doesn't ask again.
    pub async fn set_listings(
        &self,
        on: bool,
        region: &str,
        accepted: &[String],
        s: &Sources,
    ) -> Result<ListingSettings, Error> {
        let (region, accepted) = (region.to_string(), accepted.to_vec());
        let has_key = s.meta.config().tmdb().is_some();
        self.db
            .write(move |tx| {
                let now_on = read_settings(tx);
                let already = now_on.accepted == LISTINGS_VERSION;
                let region = validate_request(
                    on,
                    if region.is_empty() { &now_on.region } else { &region },
                    &accepted,
                    already,
                    has_key,
                )
                .map_err(|e: ListingsError| Error::invalid("listings", e.to_string()))?;
                if on && !already {
                    set_kv(tx, "listingsAccepted", LISTINGS_VERSION)?;
                    set_kv(tx, "listingsAcceptedAt", &crate::now().to_string())?;
                }
                set_kv(tx, "listingsOn", if on { "1" } else { "0" })?;
                if !region.is_empty() {
                    if region != now_on.region {
                        tx.execute("DELETE FROM listing_checks", [])?;
                        tx.execute("DELETE FROM item_listings", [])?;
                    }
                    set_kv(tx, "listingsRegion", &region)?;
                }
                Ok::<_, Error>(read_settings(tx))
            })
            .await
    }

    /// Asks the services which listed titles of a library they carry, for titles not asked about lately. At most
    /// `limit` titles a call. Returns how many were asked.
    pub async fn check_listings(&self, library: i64, limit: usize, s: &Sources) -> Result<usize, Error> {
        let st = self.listing_settings().await?;
        if !st.on {
            return Err(Error::invalid("listings", "Listings are off."));
        }
        let region = st.region.clone();
        let age = LISTING_MAX_AGE.as_secs() as i64;
        let (reg2, t0) = (region.clone(), now());
        let ids: Vec<i64> = self
            .db
            .read(move |c| {
                let mut stmt = c.prepare(
                    "SELECT i.id FROM items i LEFT JOIN listing_checks k ON k.item_id = i.id
                     WHERE i.library_id = ?1 AND i.kind IN ('movie', 'show') AND i.missing = 0
                       AND (k.item_id IS NULL OR k.region != ?2 OR k.checked_at < ?3) ORDER BY i.id LIMIT ?4",
                )?;
                Ok::<_, Error>(
                    stmt.query_map(params![library, reg2, t0 - age, limit as i64], |r| r.get(0))?
                        .collect::<Result<_, _>>()?,
                )
            })
            .await?;
        let mut asked = 0;
        for id in ids {
            let inp = Box::pin(self.db.read(move |c| read_inputs(c, id))).await?;
            let t = &inp.title.state;
            let r = s
                .meta
                .check_listing(
                    if t.kind == TitleKind::Show { TitleKind::Show } else { TitleKind::Film },
                    t.field("title"),
                    t.field("year").parse().ok(),
                    t.provider.clone(),
                    t.meta.match_state == wms_metadata::merge::MatchState::None,
                    &region,
                )
                .await;
            let Ok((tmdb_kind, tmdb_id, offers)) = r else { continue }; // not asked again until it answers
            asked += 1;
            let region = region.clone();
            self.db
                .write(move |tx| {
                    tx.execute("DELETE FROM item_listings WHERE item_id = ?1", [id])?;
                    for o in &offers {
                        tx.execute(
                            "INSERT OR IGNORE INTO item_listings (item_id, service, name, offer, checked_at)
                             VALUES (?1, ?2, ?3, ?4, ?5)",
                            params![id, o.key, o.name, o.offer, now()],
                        )?;
                    }
                    tx.execute(
                        "INSERT INTO listing_checks (item_id, region, checked_at, tmdb_kind, tmdb_id)
                         VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (item_id) DO UPDATE
                         SET region = ?2, checked_at = ?3, tmdb_kind = ?4, tmdb_id = ?5",
                        params![id, region, now(), tmdb_kind, tmdb_id],
                    )?;
                    Ok::<_, Error>(())
                })
                .await?;
        }
        Ok(asked)
    }

    /// The services that list titles of a library, with how many each lists.
    pub async fn listed_services(&self, library: Option<i64>) -> Result<Vec<ListedService>, Error> {
        self.db
            .read(move |c| {
                let mut stmt = c.prepare(
                    "SELECT l.service, min(l.name), count(*) FROM item_listings l JOIN items i ON i.id = l.item_id
                     WHERE i.missing = 0 AND (?1 IS NULL OR i.library_id = ?1) GROUP BY l.service ORDER BY 3 DESC, 2",
                )?;
                Ok::<_, Error>(
                    stmt.query_map([library], |r| {
                        Ok(ListedService { key: r.get(0)?, name: r.get(1)?, titles: r.get(2)? })
                    })?
                    .collect::<Result<_, _>>()?,
                )
            })
            .await
    }

    /// The titles of this server that a service lists.
    pub async fn titles_on_service(&self, service: &str, library: Option<i64>) -> Result<Vec<i64>, Error> {
        let service = service.to_string();
        self.db
            .read(move |c| {
                let mut stmt = c.prepare(
                    "SELECT l.item_id FROM item_listings l JOIN items i ON i.id = l.item_id
                     WHERE l.service = ?1 AND i.missing = 0 AND (?2 IS NULL OR i.library_id = ?2) ORDER BY i.sort_title",
                )?;
                Ok::<_, Error>(stmt.query_map(params![service, library], |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await
    }
}
