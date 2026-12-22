// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Lyrics from online: the owner's mirror of LRCLIB, Musixmatch with the owner's key, and LRCLIB itself, asked in
//! that order. Nothing is asked unless [`Settings`] says so, and a source is only ever told the title, artist, album
//! and length: never a path, a file name or who is listening.
//!
//! One song is looked up at a time for the whole server, a lookup has a time budget, and a source that can't be
//! reached is left alone for a while.

mod lrclib;
mod musixmatch;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::{Semaphore, SemaphorePermit};
use tokio::time::Instant;
use wms_metadata::{Fetch, Request};

use crate::settings::Settings;

/// How long one request may take.
const REQUEST_TIME: Duration = Duration::from_secs(12);
/// How long one lookup may take in all, whichever sources it asks.
const LOOKUP_TIME: Duration = Duration::from_secs(20);
/// How long a lookup waits for another to finish before saying it is busy.
const TURN_WAIT: Duration = Duration::from_millis(500);
/// How long a source that couldn't be reached is left alone.
pub const DOWN_FOR: Duration = Duration::from_secs(15 * 60);
/// The most bytes of an answer that are read.
const MAX_ANSWER: usize = 4 << 20;
/// How far a result's length may be from the song's.
const LENGTH_SLACK_MS: i64 = 4000;
/// The longest words a search takes.
pub const MAX_SEARCH: usize = 300;

/// Who is asking, as LRCLIB asks apps to say.
pub const USER_AGENT: &str = "WittyMediaServer (https://github.com/wittywilla/WittyMediaServer)";

/// A place lyrics come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    /// The owner's own copy of LRCLIB.
    Mirror,
    /// Musixmatch, with the owner's key.
    Musixmatch,
    /// The public LRCLIB service.
    Lrclib,
}

impl Provider {
    /// The name it is kept and asked for by.
    pub fn id(self) -> &'static str {
        match self {
            Provider::Mirror => "mirror",
            Provider::Musixmatch => "musixmatch",
            Provider::Lrclib => "lrclib",
        }
    }

    /// The provider of that name.
    pub fn from_id(id: &str) -> Option<Provider> {
        [Provider::Mirror, Provider::Musixmatch, Provider::Lrclib].into_iter().find(|p| p.id() == id)
    }
}

/// Everything a source is told about a song.
#[derive(Debug, Clone, Default)]
pub struct Query {
    /// The artist, if known.
    pub artist: String,
    /// The title. Without one nothing is asked.
    pub title: String,
    /// The album, if known.
    pub album: String,
    /// The length in milliseconds, if known.
    pub duration_ms: Option<i64>,
}

impl Query {
    fn seconds(&self) -> Option<i64> {
        self.duration_ms.filter(|&d| d > 0).map(|d| (d + 500) / 1000)
    }
}

/// Lyrics from a source. `instrumental` means the source says there are no words: an answer, not a failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Who said so.
    pub provider: Provider,
    /// The source's id for it, to ask again by.
    pub id: String,
    /// The title as the source has it.
    pub title: String,
    /// The artist as the source has it.
    pub artist: String,
    /// The album as the source has it.
    pub album: String,
    /// The length the source has for it.
    pub duration_ms: Option<i64>,
    /// LRC, or empty.
    pub synced: String,
    /// Words alone, or empty.
    pub plain: String,
    /// There are no words.
    pub instrumental: bool,
}

impl Found {
    /// The text to keep: the timed one if there is one.
    pub fn text(&self) -> &str {
        let text = if self.synced.trim().is_empty() { &self.plain } else { &self.synced };
        crate::lrc::capped(text)
    }

    fn says_something(&self) -> bool {
        self.instrumental || !self.text().trim().is_empty()
    }
}

/// The result that fits the song: nearest in length among those that say something, timed ones preferred; none
/// further than a few seconds off, since another version has the wrong timing even with the right words.
pub fn best_match(found: Vec<Found>, q: &Query) -> Option<Found> {
    found
        .into_iter()
        .filter(Found::says_something)
        .filter_map(|f| {
            let off = match (q.duration_ms.filter(|&d| d > 0), f.duration_ms.filter(|&d| d > 0)) {
                (Some(a), Some(b)) => a.abs_diff(b),
                _ => 0,
            };
            (off <= LENGTH_SLACK_MS as u64).then_some(((f.synced.trim().is_empty(), off), f))
        })
        .min_by_key(|(score, _)| *score)
        .map(|(_, f)| f)
}

/// Why a source gave no answer. The text never holds an address or a key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OnlineError {
    /// It couldn't be reached, or answered with an error.
    #[error("{0} did not answer")]
    Unreachable(&'static str),
    /// What it sent made no sense.
    #[error("{0} sent something unreadable")]
    Unreadable(&'static str),
    /// The key was refused, or its plan has no lyrics.
    #[error("that key was refused, or its plan doesn't include lyrics")]
    NeedsPlan,
    /// Another song is being looked up.
    #[error("still looking up another song's lyrics: try again in a moment")]
    Busy,
    /// A result asked for by id isn't there.
    #[error("that result isn't there any more")]
    Gone,
}

/// Asks the sources. One per server.
pub struct Online {
    public: Arc<dyn Fetch>,
    home: Arc<dyn Fetch>,
    down: Mutex<HashMap<String, (Instant, OnlineError)>>,
    slot: Semaphore,
}

/// One source, set up from the settings.
enum Asker {
    Lrclib { base: String, provider: Provider },
    Musixmatch { key: wms_metadata::Secret },
}

impl Asker {
    fn provider(&self) -> Provider {
        match self {
            Asker::Lrclib { provider, .. } => *provider,
            Asker::Musixmatch { .. } => Provider::Musixmatch,
        }
    }

    /// Tells a mirror moved somewhere else from the old one, so it is asked straight away.
    fn key(&self) -> String {
        match self {
            Asker::Lrclib { base, .. } => format!("{}|{base}", self.provider().id()),
            Asker::Musixmatch { key } => format!("musixmatch|{}", key.expose()),
        }
    }
}

fn askers(settings: &Settings) -> Vec<Asker> {
    if !settings.online {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mirror = settings.mirror.trim().trim_end_matches('/');
    if !mirror.is_empty() && crate::settings::check_mirror(mirror).is_ok() {
        out.push(Asker::Lrclib { base: mirror.to_string(), provider: Provider::Mirror });
    }
    if !settings.musixmatch_key.is_empty() {
        out.push(Asker::Musixmatch { key: settings.musixmatch_key.clone() });
    }
    if settings.lrclib {
        out.push(Asker::Lrclib { base: lrclib::HOME.to_string(), provider: Provider::Lrclib });
    }
    out
}

/// What one request gave.
enum Reply {
    Json(serde_json::Value),
    Missing,
}

async fn get_json(fetch: &dyn Fetch, url: String, name: &'static str) -> Result<Reply, OnlineError> {
    let mut req = Request::get(url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/json")
        .timeout(REQUEST_TIME)
        .max_bytes(MAX_ANSWER);
    req.follow_redirects = false;
    let res = fetch.fetch(req).await.map_err(|_| OnlineError::Unreachable(name))?;
    match res.status {
        200 => serde_json::from_slice(&res.body).map(Reply::Json).map_err(|_| OnlineError::Unreadable(name)),
        404 => Ok(Reply::Missing),
        _ => Err(OnlineError::Unreachable(name)),
    }
}

impl Online {
    /// Asks public services through `public`, which should reach the internet only
    /// ([`wms_metadata::HttpFetch::new`]), and the owner's mirror through `home`, which may also reach the home
    /// network ([`wms_metadata::HttpFetch::home_network`]).
    pub fn new(public: Arc<dyn Fetch>, home: Arc<dyn Fetch>) -> Online {
        Online { public, home, down: Mutex::default(), slot: Semaphore::new(1) }
    }

    fn fetch(&self, asker: &Asker) -> &dyn Fetch {
        match asker {
            Asker::Lrclib { provider: Provider::Mirror, .. } => self.home.as_ref(),
            _ => self.public.as_ref(),
        }
    }

    /// The turn to look something up.
    pub async fn turn(&self) -> Result<SemaphorePermit<'_>, OnlineError> {
        match tokio::time::timeout(TURN_WAIT, self.slot.acquire()).await {
            Ok(Ok(permit)) => Ok(permit),
            _ => Err(OnlineError::Busy),
        }
    }

    fn down(&self, key: &str) -> Option<OnlineError> {
        let mut down = self.down.lock().unwrap_or_else(PoisonError::into_inner);
        down.retain(|_, (since, _)| since.elapsed() < DOWN_FOR);
        down.get(key).map(|(_, why)| why.clone())
    }

    fn mark(&self, key: String, failed: Option<OnlineError>) {
        let mut down = self.down.lock().unwrap_or_else(PoisonError::into_inner);
        match failed {
            Some(why) => down.insert(key, (Instant::now(), why)),
            None => down.remove(&key),
        };
    }

    /// The best lyrics for a song from the sources that are on. `Ok(None)`: they all answered, and have nothing.
    /// An error: at least one couldn't answer, and none of the others had it. `again` also asks sources that were
    /// down a moment ago. Take [`Online::turn`] first.
    pub async fn lookup(&self, settings: &Settings, q: &Query, again: bool) -> Result<Option<Found>, OnlineError> {
        if q.title.trim().is_empty() {
            return Ok(None);
        }
        let until = Instant::now() + LOOKUP_TIME;
        let mut failed = None;
        for asker in askers(settings) {
            let key = asker.key();
            if let Some(why) = self.down(&key).filter(|_| !again) {
                failed = Some(why);
                continue;
            }
            let ask = async {
                match &asker {
                    Asker::Lrclib { base, provider } => lrclib::get(self.fetch(&asker), base, *provider, q).await,
                    Asker::Musixmatch { key } => musixmatch::get(self.fetch(&asker), key.expose(), q).await,
                }
            };
            let answer = match tokio::time::timeout_at(until, ask).await {
                Ok(answer) => answer,
                Err(_) => Err(OnlineError::Unreachable(asker.provider().id())),
            };
            match answer {
                Ok(found) => {
                    self.mark(key, None);
                    if found.is_some() {
                        return Ok(found);
                    }
                }
                Err(why) => {
                    tracing::warn!(source = asker.provider().id(), "lyrics source left alone for a while: {why}");
                    self.mark(key, Some(why.clone()));
                    failed = Some(why);
                }
            }
            if Instant::now() >= until {
                break;
            }
        }
        failed.map_or(Ok(None), Err)
    }

    /// What might match, from every source that is on, for someone choosing by hand. `words` searches by text;
    /// empty, by the song's title and artist.
    pub async fn search(&self, settings: &Settings, q: &Query, words: &str) -> Result<Vec<Found>, OnlineError> {
        let mut out = Vec::new();
        let mut failed = None;
        for asker in askers(settings) {
            let found = match &asker {
                Asker::Lrclib { base, provider } => {
                    lrclib::search(self.fetch(&asker), base, *provider, q, words).await
                }
                Asker::Musixmatch { key } => musixmatch::search(self.fetch(&asker), key.expose(), q).await,
            };
            match found {
                Ok(list) => out.extend(list),
                Err(why) => failed = Some(why),
            }
        }
        match failed {
            Some(why) if out.is_empty() => Err(why),
            _ => Ok(out),
        }
    }

    /// One result of a search again, by its provider and id. `None` when that provider isn't on.
    pub async fn by_id(
        &self,
        settings: &Settings,
        provider: Provider,
        id: &str,
    ) -> Result<Option<Found>, OnlineError> {
        let Some(asker) = askers(settings).into_iter().find(|a| a.provider() == provider) else { return Ok(None) };
        let found = match &asker {
            Asker::Lrclib { base, provider } => lrclib::by_id(self.fetch(&asker), base, *provider, id).await?,
            Asker::Musixmatch { key } => musixmatch::by_id(self.fetch(&asker), key.expose(), id).await?,
        };
        found.map(Some).ok_or(OnlineError::Gone)
    }
}

#[cfg(test)]
mod tests;
