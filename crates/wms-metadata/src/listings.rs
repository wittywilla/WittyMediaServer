// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Streaming listings (LIB-118, LIB-119): which services currently list a title, so someone used
//! to a service can find what they have that it also has. Nothing plays from those services and
//! no account with them is used: it only sorts local media. It is off until every statement has
//! been accepted, needs the owner's own TMDB key, and every screen says so and dates it.
//!
//! The data is TMDB's watch providers, which come from JustWatch, and has to be credited as such.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::jv::{arr, at, i, s};
use crate::logos::{brand_key, clean_brand_name};
use crate::matching::score_match;
use crate::merge::TitleKind;
use crate::model::{Kind, LibType, Source};
use crate::sources::Sources;
use crate::tmdb::enc;

/// Goes up if what the owner accepted changes enough to ask again.
pub const LISTINGS_VERSION: &str = "1";

/// The separate things the owner has to accept. Each has to be sent back to turn listings on.
pub const ACKNOWLEDGEMENTS: [&str; 4] = ["not-streaming", "no-affiliation", "may-be-wrong", "sends-titles"];

/// How old an answer can be before it is asked again.
pub const LISTING_MAX_AGE: Duration = Duration::from_secs(14 * 24 * 3600);

/// The score a title found by name needs before its listings are believed: a wrong guess would say
/// something is on a service when it isn't.
pub const LISTING_MIN_SCORE: u8 = 90;

/// The credit TMDB requires, in the words shown everywhere.
pub const ATTRIBUTION: &str =
    "Listings from JustWatch, through TMDB. This product uses the TMDB API but is not endorsed or certified by TMDB.";

/// What can be wrong with a request to turn listings on or change them.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ListingsError {
    /// A region is two capital letters.
    #[error("a region is two letters, such as US")]
    BadRegion,
    /// Every statement has to be accepted first.
    #[error("every statement has to be accepted before listings can be turned on")]
    NotAccepted,
    /// There is no TMDB key.
    #[error("listings need a free TMDB key first: add one under Built-in agents")]
    NoKey,
}

/// Checks a request to turn listings on: the region (two letters, upper-cased) and that every
/// acknowledgement was sent (unless already on: what was accepted stands, and changing the region
/// does not ask again). Returns the region to keep.
pub fn validate_request(
    on: bool,
    region: &str,
    accepted: &[String],
    already_on: bool,
    has_key: bool,
) -> std::result::Result<String, ListingsError> {
    let region = region.trim().to_ascii_uppercase();
    let two_letters = region.len() == 2 && region.chars().all(|c| c.is_ascii_uppercase());
    if !region.is_empty() && !two_letters {
        return Err(ListingsError::BadRegion);
    }
    if on {
        let have: HashSet<&str> = accepted.iter().map(String::as_str).collect();
        if !already_on && !ACKNOWLEDGEMENTS.iter().all(|a| have.contains(a)) {
            return Err(ListingsError::NotAccepted);
        }
        if !has_key {
            return Err(ListingsError::NoKey);
        }
    }
    Ok(region)
}

/// Kinds of watch offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OfferKind {
    /// With a subscription.
    Stream,
    /// Free.
    Free,
    /// Free with adverts.
    Ads,
    /// Rent.
    Rent,
    /// Buy.
    Buy,
}

impl OfferKind {
    /// What "on a service" means: a subscription, free or with adverts. Rentals and purchases are
    /// not what is on a service.
    pub fn is_on_service(self) -> bool {
        matches!(self, OfferKind::Stream | OfferKind::Free | OfferKind::Ads)
    }
}

/// One service offering a title one way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchOffer {
    /// TMDB's id for the service.
    pub provider_id: i64,
    /// The service's key (see [`brand_key`]).
    pub key: String,
    /// Its name.
    pub name: String,
    /// How it offers the title.
    pub kind: OfferKind,
    /// The service's logo on TMDB's image host.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub logo: String,
    /// TMDB's display priority.
    pub priority: i64,
}

/// Everything TMDB says about a title in one region.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchOffers {
    /// TMDB's page for the title's offers in the region.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link: String,
    /// The offers.
    pub offers: Vec<WatchOffer>,
}

/// One service listing a title, as the library keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListingOffer {
    /// The service's key.
    pub key: String,
    /// Its name.
    pub name: String,
    /// "subscription", "free" or "ads".
    pub offer: String,
}

/// Where kept where-to-watch answers live. The library backs this with its database; the default
/// keeps them in memory.
pub trait WatchStore: Send + Sync {
    /// A kept answer for this key, when one is younger than [`LISTING_MAX_AGE`].
    fn get(&self, key: &str) -> Option<WatchOffers>;
    /// Keeps an answer.
    fn put(&self, key: &str, offers: &WatchOffers);
    /// Forgets everything.
    fn clear(&self);
}

/// Keeps answers in memory for the life of the process.
#[derive(Default)]
pub struct MemoryWatchStore(Mutex<BTreeMap<String, (std::time::Instant, WatchOffers)>>);

impl WatchStore for MemoryWatchStore {
    fn get(&self, key: &str) -> Option<WatchOffers> {
        let m = self.0.lock().ok()?;
        m.get(key).filter(|(t, _)| t.elapsed() < LISTING_MAX_AGE).map(|(_, o)| o.clone())
    }
    fn put(&self, key: &str, offers: &WatchOffers) {
        if let Ok(mut m) = self.0.lock() {
            m.insert(key.to_string(), (std::time::Instant::now(), offers.clone()));
        }
    }
    fn clear(&self) {
        if let Ok(mut m) = self.0.lock() {
            m.clear();
        }
    }
}

impl Sources {
    /// Every way a title can be watched in a region: `tv` says a show, else a film; `id` is TMDB's.
    /// Nothing known in the region is an empty answer, not an error. The data is JustWatch's.
    pub async fn watch_offers(&self, tv: bool, id: &str, region: &str) -> Result<WatchOffers> {
        let region = region.trim().to_ascii_uppercase();
        if region.len() != 2 || !region.chars().all(|c| c.is_ascii_uppercase()) {
            return Err(Error::Refused("a region is two letters".into()));
        }
        let key = format!("{}|{id}|{region}", if tv { "tv" } else { "movie" });
        if let Some(o) = self.watch.get(&key) {
            return Ok(o);
        }
        let v =
            self.tmdb_get(&format!("/{}/{}/watch/providers", if tv { "tv" } else { "movie" }, enc(id)), &[]).await?;
        let mut out = WatchOffers::default();
        let res = at(at(&v, "results"), &region);
        if !res.is_null() {
            let link = s(at(res, "link"));
            if let Ok(u) = url::Url::parse(&link)
                && u.scheme() == "https"
                && matches!(u.host_str(), Some("www.themoviedb.org" | "themoviedb.org"))
            {
                out.link = link;
            }
            let mut seen = HashSet::new();
            for (field, kind) in [
                ("flatrate", OfferKind::Stream),
                ("free", OfferKind::Free),
                ("ads", OfferKind::Ads),
                ("rent", OfferKind::Rent),
                ("buy", OfferKind::Buy),
            ] {
                for p in arr(at(res, field)) {
                    let name = clean_brand_name(&s(at(p, "provider_name")));
                    let k = brand_key(&name);
                    if k.is_empty() || !seen.insert(format!("{field}|{k}")) || out.offers.len() >= 200 {
                        continue;
                    }
                    let logo = s(at(p, "logo_path"));
                    let logo = if logo.starts_with('/') && !logo.contains("..") && logo.len() < 200 {
                        self.tmdb_img("w92", &logo)
                    } else {
                        String::new()
                    };
                    out.offers.push(WatchOffer {
                        provider_id: i(at(p, "provider_id")),
                        key: k,
                        name,
                        kind,
                        logo,
                        priority: i(at(p, "display_priority")),
                    });
                }
            }
        }
        self.watch.put(&key, &out);
        Ok(out)
    }

    /// Which services include a title with a subscription, for free or with adverts, one each (at
    /// most 50). Rentals and purchases are left out.
    pub async fn listing_offers(&self, tv: bool, id: &str, region: &str) -> Result<Vec<ListingOffer>> {
        let all = self.watch_offers(tv, id, region).await?;
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for o in all.offers {
            if !o.kind.is_on_service() {
                continue;
            }
            if seen.insert(o.key.clone()) && out.len() < 50 {
                let offer = match o.kind {
                    OfferKind::Stream => "subscription",
                    OfferKind::Free => "free",
                    _ => "ads",
                };
                out.push(ListingOffer { key: o.key, name: o.name, offer: offer.into() });
            }
        }
        Ok(out)
    }

    /// Reads the listings of one title: through its TMDB match when it has one; else, unless the
    /// owner said it has no match, by name, and only when a result is nearly certain (score 90 or
    /// more). Returns the TMDB kind and id it used ("" when none) and the offers.
    pub async fn check_listing(
        &self,
        title_kind: TitleKind,
        name: &str,
        year: Option<i32>,
        provider: Option<(Source, String)>,
        no_match: bool,
        region: &str,
    ) -> Result<(String, String, Vec<ListingOffer>)> {
        self.cfg.tmdb().ok_or_else(|| Error::NotAvailable("TMDB".into()))?;
        let (mut tv, mut id) = (false, String::new());
        match provider {
            Some((Source::Tmdb, pid)) => id = pid,
            Some((Source::TmdbTv, pid)) => {
                tv = true;
                id = pid;
            }
            _ => {}
        }
        if id.is_empty() && !no_match {
            tv = title_kind == TitleKind::Show;
            let cands = if tv { self.tmdb_search_shows(name).await? } else { self.tmdb_search_movies(name).await? };
            let (mut best, mut best_score) = (String::new(), 0u8);
            for c in &cands {
                let (sc, _) = score_match(name, year, LibType::Other, &c.title, c.year, c.kind);
                if sc > best_score {
                    best = c.id.clone();
                    best_score = sc;
                }
            }
            if best_score >= LISTING_MIN_SCORE {
                id = best;
            }
        }
        if id.is_empty() {
            return Ok((String::new(), String::new(), vec![]));
        }
        let offers = self.listing_offers(tv, &id, region).await?;
        Ok((if tv { "tv" } else { "movie" }.into(), id, offers))
    }

    /// Forgets every kept where-to-watch answer.
    pub fn clear_watch_cache(&self) {
        self.watch.clear();
    }
}

/// A [`Kind`] as TMDB spells it for watch providers.
pub fn tmdb_kind(k: Kind) -> &'static str {
    if k == Kind::Show { "tv" } else { "movie" }
}

/// Shares one in-memory store between sources, for tests and tools.
pub fn memory_store() -> Arc<dyn WatchStore> {
    Arc::new(MemoryWatchStore::default())
}
