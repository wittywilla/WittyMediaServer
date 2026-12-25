// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A song's lyrics, from the most trusted place to the least: a correction made on this server, the song's
//! `.wittyaudio`, the `.lrc` or `.txt` beside it, the song's own tags, then online, and online only when the owner has
//! turned it on.
//!
//! The caller says who is asking and has already checked that they may hear the song.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;
use wms_db::Db;
use wms_media::Tools;

use crate::listen::{self, MIN_LINES};
use crate::lrc::{self, Doc, Line};
use crate::online::{Found, MAX_SEARCH, Online, OnlineError, Provider, Query};
use crate::settings::Settings;
use crate::store::{self, Kept, Table};
use crate::{Error, MAX_BYTES, beside, tags};

/// Ask again after this long when the sources had nothing.
const NOT_FOUND_FOR: Duration = Duration::from_secs(14 * 24 * 60 * 60);
/// The furthest a person may move a song's lines from where they start.
pub const MAX_OWN_OFFSET_MS: i64 = 120_000;
/// The most songs waiting to be listened to; more are heard when they are asked for again.
const MAX_WAITING: usize = 16;

/// The song whose lyrics are asked about.
#[derive(Debug, Clone, Default)]
pub struct Song {
    /// Its library item.
    pub id: i64,
    /// Its file, when this server can read it.
    pub path: Option<PathBuf>,
    /// What online sources may be told about it.
    pub query: Query,
    /// Whether it may be looked up online at all (it is in a music library).
    pub online_allowed: bool,
    /// The voice separated from the music, when there is one: far clearer to listen to than the mix.
    pub voice: Option<PathBuf>,
    /// What the song's `.wittyaudio` holds, when it has words.
    pub companion: Option<Companion>,
}

/// The words of a song's `.wittyaudio`. The caller reads the file; this crate only ranks it.
#[derive(Debug, Clone, Default)]
pub struct Companion {
    /// The words, and the lines when timed.
    pub doc: Doc,
    /// It says there are no words to sing.
    pub instrumental: bool,
}

/// Who asks, and about what. A music video shares its song's lyrics, but not its offsets.
#[derive(Debug, Clone, Copy)]
pub struct Asked {
    /// The account.
    pub account: i64,
    /// The item they are playing: the song, or a video of it.
    pub item: i64,
    /// Where the lines start in that item: 0 for a song, where the song starts for a video.
    pub default_ms: i64,
}

/// Where lyrics came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A correction made on this server, typed or chosen from a provider.
    Override(Option<Provider>),
    /// The song's `.wittyaudio`.
    Companion,
    /// The `.lrc` or `.txt` beside the song.
    Sidecar,
    /// The song's own tags.
    Embedded,
    /// An online lookup.
    Online(Provider),
}

impl Source {
    /// Its short name.
    pub fn id(self) -> &'static str {
        match self {
            Source::Override(_) => "override",
            Source::Companion => "wittyaudio",
            Source::Sidecar => "sidecar",
            Source::Embedded => "embedded",
            Source::Online(p) => p.id(),
        }
    }

    /// The online service to credit, if the words came from one: its name and address.
    pub fn credit(self) -> Option<(&'static str, &'static str)> {
        match self {
            Source::Override(Some(p)) | Source::Online(p) => match p {
                Provider::Lrclib => Some(("LRCLIB", "https://lrclib.net")),
                Provider::Musixmatch => Some(("Musixmatch", "https://www.musixmatch.com")),
                Provider::Mirror => None,
            },
            _ => None,
        }
    }
}

/// What listening to the song says about its timing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Timing {
    /// Not for these lyrics: none timed, too few lines, no FFmpeg or no file.
    #[default]
    None,
    /// Being listened to now: ask again in a moment.
    Working,
    /// Listened, and nothing stood out: the lines stay where they are.
    Kept,
    /// The lines move this far.
    Set(i64),
}

/// A song's lyrics, as they stand.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    /// Where they are from; `None` when there are none.
    pub source: Option<Source>,
    /// The words, and the lines when timed.
    pub doc: Doc,
    /// There are no words to sing.
    pub instrumental: bool,
    /// How much later to show each line, for this person.
    pub offset_ms: i64,
    /// What listening found.
    pub timing: Timing,
    /// This server may look this song up.
    pub online: bool,
    /// Online was asked and had nothing.
    pub tried: bool,
    /// Why online couldn't answer just now.
    pub failed: Option<OnlineError>,
}

/// The server's lyrics. Cloning it is cheap.
#[derive(Clone)]
pub struct Lyrics {
    db: Db,
    /// FFmpeg, once it has been found.
    tools: Arc<OnceLock<Tools>>,
    online: Arc<Online>,
    /// Songs being, or waiting to be, listened to.
    listening: Arc<Mutex<HashSet<(i64, String)>>>,
    /// Lines that couldn't be listened to, so a song that can't be decoded isn't tried on every request.
    deaf: Arc<Mutex<HashSet<(i64, String)>>>,
    one: Arc<Semaphore>,
}

impl std::fmt::Debug for Lyrics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lyrics").finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Tells one set of line times and one sound from another.
fn lines_key(starts: &[i64], from: &str) -> String {
    let mut hash = Sha256::new();
    for t in starts {
        hash.update(t.to_le_bytes());
    }
    let hex: String = hash.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("{hex}-{from}")
}

fn kept_now(text: &str, instrumental: bool, provider: Option<Provider>) -> Kept {
    Kept { text: text.to_string(), instrumental, provider: provider.map(|p| p.id().to_string()), at: store::now() }
}

impl Lyrics {
    /// Over an open database whose library tables exist. Brings the lyrics tables up to date. Until
    /// [`Lyrics::use_tools`], songs are not listened to and only ID3 tags are read.
    pub async fn start(db: Db, online: Online) -> Result<Lyrics, Error> {
        db.area(store::area()).await?;
        Ok(Lyrics {
            db,
            tools: Arc::default(),
            online: Arc::new(online),
            listening: Arc::default(),
            deaf: Arc::default(),
            one: Arc::new(Semaphore::new(1)),
        })
    }

    /// Gives it FFmpeg, which the server looks for after it has started. The first one given stays.
    pub fn use_tools(&self, tools: Tools) {
        let _ = self.tools.set(tools);
    }

    /// The lyrics of a song for one account. Online is asked only with `fetch`, which a player sends when someone
    /// opens the lyrics, not for every song that plays; `again` asks even if it was asked before.
    pub async fn get(
        &self,
        song: &Song,
        asked: Asked,
        settings: &Settings,
        fetch: bool,
        again: bool,
    ) -> Result<Answer, Error> {
        let mut out = Answer { online: song.online_allowed && settings.any_source(), ..Answer::default() };
        if let Some(kept) = store::kept(&self.db, Table::Overrides, song.id).await? {
            let provider = kept.provider.as_deref().and_then(Provider::from_id);
            out.source = Some(Source::Override(provider));
            out.instrumental = kept.instrumental;
            out.doc = lrc::parse(&kept.text);
        } else if let Some(own) = &song.companion {
            out.source = Some(Source::Companion);
            out.instrumental = own.instrumental;
            out.doc = own.doc.clone();
        } else if let Some((doc, source)) = self.local(song).await {
            out.source = Some(source);
            out.doc = doc;
        } else {
            self.looked_up(song, settings, fetch, again, &mut out).await?;
        }
        let (own, shared) = store::offsets(&self.db, asked.account, asked.item).await?;
        // Only a song's own lines are listened for: a video's start is its link's.
        // Times in a `.wittyaudio` were set against this very song, so nothing moves them by ear.
        if asked.item == song.id && out.doc.synced() && out.source != Some(Source::Companion) {
            out.timing = self.timing(song, &out.doc.lines).await?;
        }
        let heard = match out.timing {
            Timing::Set(ms) => Some(ms),
            _ => None,
        };
        out.offset_ms = own.or(shared).or(heard).unwrap_or(asked.default_ms);
        Ok(out)
    }

    /// What is beside and inside the song.
    async fn local(&self, song: &Song) -> Option<(Doc, Source)> {
        let path = song.path.clone()?;
        let beside_song = path.clone();
        let doc = tokio::task::spawn_blocking(move || beside::read(&beside_song)).await.unwrap_or_default();
        if !doc.is_empty() {
            return Some((doc, Source::Sidecar));
        }
        let doc = tags::embedded(self.tools.get(), &path).await;
        (!doc.is_empty()).then_some((doc, Source::Embedded))
    }

    /// The kept answer from online, asking first if asked to and it is due.
    async fn looked_up(
        &self,
        song: &Song,
        settings: &Settings,
        fetch: bool,
        again: bool,
        out: &mut Answer,
    ) -> Result<(), Error> {
        let mut kept = store::kept(&self.db, Table::Cache, song.id).await?;
        let due = |k: &Option<Kept>| {
            k.as_ref()
                .is_none_or(|k| again || (k.provider.is_none() && store::now() - k.at > NOT_FOUND_FOR.as_secs() as i64))
        };
        if fetch && out.online && due(&kept) {
            match self.ask(song, settings, again).await {
                Ok(fresh) => kept = fresh.or(kept),
                Err(Error::Online(why)) => out.failed = Some(why),
                Err(e) => return Err(e),
            }
        }
        match kept {
            Some(Kept { provider: Some(p), text, instrumental, .. }) => {
                out.source = Provider::from_id(&p).map(Source::Online);
                out.instrumental = instrumental;
                out.doc = lrc::parse(&text);
            }
            Some(_) => out.tried = true,
            None => {}
        }
        Ok(())
    }

    /// Looks a song up and keeps the answer. A failure is not kept: it may answer next time.
    async fn ask(&self, song: &Song, settings: &Settings, again: bool) -> Result<Option<Kept>, Error> {
        if song.query.title.trim().is_empty() {
            return Ok(None);
        }
        let _turn = self.online.turn().await?;
        // Someone else may have just asked about this song while we waited.
        if !again
            && let Some(kept) = store::kept(&self.db, Table::Cache, song.id).await?
            && kept.provider.is_some()
        {
            return Ok(Some(kept));
        }
        let kept = match self.online.lookup(settings, &song.query, again).await? {
            Some(found) => kept_now(found.text(), found.instrumental, Some(found.provider)),
            None => kept_now("", false, None),
        };
        store::save_cache(&self.db, song.id, kept.clone()).await?;
        Ok(Some(kept))
    }

    /// What is known about where these lines belong, starting to listen if nothing is.
    async fn timing(&self, song: &Song, lines: &[Line]) -> Result<Timing, Error> {
        let starts = listen::line_starts(lines);
        let (Some(tools), Some(path)) = (self.tools.get(), &song.path) else { return Ok(Timing::None) };
        if starts.len() < MIN_LINES {
            return Ok(Timing::None);
        }
        let (sound, from) = match &song.voice {
            Some(voice) => (voice.clone(), "voice"),
            None => (path.clone(), "song"),
        };
        let key = lines_key(&starts, from);
        if let Some(ms) = store::timing(&self.db, song.id, listen::VERSION, key.clone()).await? {
            return Ok(if ms == 0 { Timing::Kept } else { Timing::Set(ms) });
        }
        let job = (song.id, key);
        if lock(&self.deaf).contains(&job) {
            return Ok(Timing::None);
        }
        {
            let mut listening = lock(&self.listening);
            if listening.contains(&job) {
                return Ok(Timing::Working);
            }
            if listening.len() >= MAX_WAITING {
                return Ok(Timing::None);
            }
            listening.insert(job.clone());
        }
        let this = self.clone();
        let ffmpeg = tools.ffmpeg.clone();
        tokio::spawn(async move {
            // One song at a time.
            let _one = this.one.acquire().await;
            match listen::curve_of(&ffmpeg, &sound).await {
                Ok(curve) => {
                    let heard = listen::best_offset(curve.points(), &starts);
                    tracing::info!(
                        item = job.0,
                        offset_ms = heard.offset_ms,
                        sure = heard.sure,
                        "lyrics timed by listening"
                    );
                    let saved = store::save_timing(
                        &this.db,
                        job.0,
                        listen::VERSION,
                        job.1.clone(),
                        heard.offset_ms,
                        heard.sure,
                    );
                    if let Err(e) = saved.await {
                        tracing::warn!(item = job.0, "couldn't keep the lyrics' timing: {e}");
                    }
                }
                Err(e) => {
                    tracing::info!(item = job.0, "the song couldn't be listened to: {e}");
                    lock(&this.deaf).insert(job.clone());
                }
            }
            lock(&this.listening).remove(&job);
        });
        Ok(Timing::Working)
    }

    /// Whether any song is being listened to.
    pub fn listening(&self) -> bool {
        !lock(&self.listening).is_empty()
    }

    /// Corrects a song's lyrics for everyone: LRC or plain words.
    pub async fn save_text(&self, song: i64, by: i64, text: &str) -> Result<(), Error> {
        if text.len() > MAX_BYTES {
            return Err(Error::Invalid("expected lyrics of at most 256 KB"));
        }
        if lrc::parse(text).is_empty() {
            return Err(Error::Invalid("there are no words in that"));
        }
        store::save_override(&self.db, song, kept_now(text, false, None), by).await
    }

    /// Says a song has no words.
    pub async fn save_instrumental(&self, song: i64, by: i64) -> Result<(), Error> {
        store::save_override(&self.db, song, kept_now("", true, None), by).await
    }

    /// Takes a search result as the song's lyrics.
    pub async fn choose(
        &self,
        song: i64,
        by: i64,
        settings: &Settings,
        provider: Provider,
        id: &str,
    ) -> Result<(), Error> {
        let found =
            self.online.by_id(settings, provider, id).await?.ok_or(Error::Off("that source isn't turned on"))?;
        if found.text().trim().is_empty() && !found.instrumental {
            return Err(Error::Invalid("there are no words in that"));
        }
        store::save_override(&self.db, song, kept_now(found.text(), found.instrumental, Some(provider)), by).await
    }

    /// Searches online for someone choosing by hand: by `words`, or by the song's title and artist when empty.
    pub async fn search(&self, song: &Song, settings: &Settings, words: &str) -> Result<Vec<Found>, Error> {
        if words.chars().count() > MAX_SEARCH {
            return Err(Error::Invalid("that search is too long"));
        }
        if !settings.any_source() {
            return Err(Error::Off("online lyrics are turned off on this server"));
        }
        Ok(self.online.search(settings, &song.query, words).await?)
    }

    /// Forgets a song's correction, lookup and learned timing.
    pub async fn forget(&self, song: i64) -> Result<(), Error> {
        lock(&self.deaf).retain(|(id, _)| *id != song);
        store::forget(&self.db, song).await
    }

    /// Forgets every online lookup.
    pub async fn clear_cache(&self) -> Result<(), Error> {
        store::clear_cache(&self.db).await
    }

    /// Sets a person's own offset. Setting it to what they would have had anyway keeps nothing, so that they follow
    /// later changes. `song` is the item whose lyrics these are.
    pub async fn set_offset(&self, song: i64, asked: Asked, offset_ms: i64) -> Result<(), Error> {
        check_offset(asked, offset_ms)?;
        let (_, shared) = store::offsets(&self.db, asked.account, asked.item).await?;
        let heard = match asked.item == song {
            true => store::last_timing(&self.db, song, listen::VERSION).await?.filter(|&ms| ms != 0),
            false => None,
        };
        let without = shared.or(heard).unwrap_or(asked.default_ms);
        store::set_offset(&self.db, asked.account, asked.item, (offset_ms != without).then_some(offset_ms)).await
    }

    /// Takes a person's own offset away.
    pub async fn clear_offset(&self, asked: Asked) -> Result<(), Error> {
        store::set_offset(&self.db, asked.account, asked.item, None).await
    }

    /// Sets the offset everyone without their own has, or takes it away. For admins.
    pub async fn set_shared_offset(&self, asked: Asked, offset_ms: Option<i64>) -> Result<(), Error> {
        if let Some(ms) = offset_ms {
            check_offset(asked, ms)?;
        }
        store::set_shared_offset(&self.db, asked.item, offset_ms).await
    }
}

fn check_offset(asked: Asked, offset_ms: i64) -> Result<(), Error> {
    if offset_ms.saturating_sub(asked.default_ms).unsigned_abs() > MAX_OWN_OFFSET_MS as u64 {
        return Err(Error::Invalid("that's more than two minutes out"));
    }
    Ok(())
}
