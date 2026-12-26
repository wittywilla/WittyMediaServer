// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server asks of the sites that publish podcasts: the feeds, the sound of an episode while somebody listens,
//! and the episodes kept on the disk. It connects only to addresses on the internet, never to this computer or the home
//! network, and never tells anybody but an administrator where an episode comes from.

use std::{
    collections::HashMap,
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use http::{StatusCode, Uri};
use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use witty_client_api::Invalid;
use wms_api::Problem;
use wms_core::Viewer;
use wms_library::{EpisodeSource, Podcast, PodcastFeed};
use wms_net::{AddressFilter, Client, Error as NetError, Options, Redirects, Request, Response};

use crate::App;
use crate::api::{library_problem, sound_type};

/// The longest feed read, and how long it may take.
const MAX_FEED: u64 = 20 << 20;
const FEED_WITHIN: Duration = Duration::from_secs(30);
/// The longest episode kept on the disk.
const MAX_EPISODE: u64 = 4 << 30;
/// What stays free on the disk however many episodes are kept.
const LEFT_FREE: u64 = 2 << 30;
/// Feeds and trackers in front of the sound lead on a few times.
const MOST_REDIRECTS: u32 = 8;
/// How long somebody waits for an episode their player needs whole.
const WAIT_FOR_FILE: Duration = Duration::from_secs(45);
/// How often it is looked whether a feed is due.
const LOOK_EVERY: Duration = Duration::from_secs(10 * 60);
/// How long whoever keeps an episode waits to be told that it is there.
const PATIENCE: Duration = Duration::from_secs(20);
/// A file nothing knows of is left alone this long: it may be on its way.
const LEFT_BEHIND: Duration = Duration::from_secs(24 * 60 * 60);
/// The directory that podcasts are found by name in.
const DIRECTORY: &str = "https://itunes.apple.com/search?media=podcast&limit=12&term=";

type Locks = Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>;

/// The one way out to the sites of podcasts.
pub(crate) struct Podcasts {
    client: Option<Client>,
    dir: PathBuf,
    /// One at a time for each episode, and for each feed.
    episodes: Locks,
    feeds: Locks,
    /// Two episodes at once at most: the line is for whoever watches something.
    room: tokio::sync::Semaphore,
}

impl std::fmt::Debug for Podcasts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Podcasts")
    }
}

/// Why a site didn't help, for whoever looks after the server. It never holds the address.
fn why(error: &NetError) -> &'static str {
    match error {
        NetError::Timeout => "The podcast's site took too long to answer.",
        NetError::TooLarge => "The podcast's site sent more than a podcast has.",
        NetError::AddressRefused => "That address isn't on the internet, so it isn't followed.",
        NetError::RedirectRefused => "The podcast's site led somewhere that isn't followed.",
        NetError::BadAddress(_) => "That isn't a web address.",
        NetError::Tls(_) | NetError::Proxy(_) | NetError::Network(_) => "The podcast's site couldn't be reached.",
    }
}

fn refused(status: StatusCode) -> &'static str {
    match status.as_u16() {
        401 | 403 => "The podcast's site wants a sign-in, or the address isn't good any more.",
        404 | 410 => "There is nothing at that address any more.",
        429 => "The podcast's site asks to be left alone for a while.",
        _ => "The podcast's site has a problem. Try again later.",
    }
}

fn web(uri: &Uri) -> bool {
    matches!(uri.scheme_str(), Some("http" | "https"))
}

/// The address of a feed as somebody typed or pasted it.
fn feed_address(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let rest = ["feed://", "podcast://", "pcast://", "itpc://"].iter().find_map(|s| typed.strip_prefix(s));
    let address = match rest {
        Some(rest) => format!("https://{rest}"),
        None if typed.contains("://") => typed.to_owned(),
        None => format!("https://{typed}"),
    };
    let uri: Uri = address.parse().ok()?;
    let host = uri.host()?;
    (web(&uri) && host.contains(['.', ':']) && !address.contains(char::is_whitespace)).then_some(address)
}

/// What the sound of an episode is sent as, from what its feed or its address says. None: nobody can tell yet.
fn known_sound(source: &EpisodeSource) -> Option<&'static str> {
    let said = source.mime.split(';').next().unwrap_or_default().trim();
    match said {
        "audio/mpeg" | "audio/mp3" | "audio/x-mp3" | "audio/mpeg3" => return Some("audio/mpeg"),
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" | "audio/x-m4b" => return Some("audio/mp4"),
        "video/mp4" | "video/x-m4v" => return Some("video/mp4"),
        "audio/aac" | "audio/aacp" => return Some("audio/aac"),
        _ => {}
    }
    let path = source.url.parse::<Uri>().ok().map(|u| u.path().to_owned()).unwrap_or_default();
    Some(sound_type(Path::new(&path))).filter(|m| matches!(*m, "audio/mpeg" | "audio/mp4" | "audio/aac"))
}

/// The ending of the file an episode is kept in.
fn ending(source: &EpisodeSource) -> &'static str {
    match known_sound(source) {
        Some("audio/mpeg") => "mp3",
        Some("audio/mp4") => "m4a",
        Some("audio/aac") => "aac",
        Some("video/mp4") => "mp4",
        _ if source.mime.contains("ogg") || source.mime.contains("opus") => "ogg",
        _ if source.mime.contains("wav") => "wav",
        _ => {
            let path = source.url.parse::<Uri>().ok().map(|u| u.path().to_lowercase()).unwrap_or_default();
            ["ogg", "opus", "wav", "flac", "mkv", "webm"].into_iter().find(|e| path.ends_with(e)).unwrap_or("mka")
        }
    }
}

/// An episode that plays from its maker's site.
#[derive(Debug, Clone)]
pub(crate) struct FarSound {
    /// Its address.
    pub url: String,
    /// What it is sent as.
    pub mime: &'static str,
}

impl FarSound {
    /// What is in it, as far as its kind says, for the rules that decide whether a device plays it as it is.
    pub(crate) fn facts(&self) -> Option<wms_media::MediaInfo> {
        let (container, codec) = match self.mime {
            "audio/mpeg" => ("mp3", "mp3"),
            "audio/aac" => ("aac", "aac"),
            _ => ("mov,mp4,m4a,3gp,3g2,mj2", "aac"),
        };
        let sound = serde_json::json!({"index": 0, "kind": "audio", "codec": codec, "audio": {"channels": 2}});
        serde_json::from_value(serde_json::json!({"container": container, "streams": [sound]})).ok()
    }
}

impl Podcasts {
    pub(crate) fn new(dir: PathBuf) -> Podcasts {
        Podcasts::reaching(dir, wms_net::is_public)
    }

    fn reaching(dir: PathBuf, allow: fn(IpAddr) -> bool) -> Podcasts {
        let mut options = Options::new("WittyMediaServer");
        options.connect_timeout = Duration::from_secs(15);
        options.read_timeout = Duration::from_secs(30);
        options.address_filter = Some(AddressFilter::new(allow));
        let client = Client::new(options);
        if let Err(error) = &client {
            tracing::warn!(cat = "podcasts", %error, "podcasts can't be followed");
        }
        Podcasts {
            client: client.ok(),
            dir,
            episodes: Locks::default(),
            feeds: Locks::default(),
            room: tokio::sync::Semaphore::new(2),
        }
    }

    async fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<Response, &'static str> {
        let client = self.client.as_ref().ok_or("Podcasts can't be followed on this server. Its log says why.")?;
        let uri: Uri = url.parse().map_err(|_| "That isn't a web address.")?;
        if !web(&uri) {
            return Err("That isn't a web address.");
        }
        let mut request = Request::get(uri).follow(Redirects::new(MOST_REDIRECTS, web));
        for (name, value) in headers.iter().filter(|(_, v)| !v.is_empty()) {
            request = request.header(name, value);
        }
        client.send(request).await.map_err(|e| why(&e))
    }

    /// The sound of an episode, or the piece of it asked for, as its site sends it.
    pub(crate) async fn sound(&self, url: &str, range: Option<&str>) -> Result<Response, &'static str> {
        self.get(url, &[("Range", range.unwrap_or_default()), ("Accept-Encoding", "identity")]).await
    }

    async fn feed(
        &self,
        p: Option<&Podcast>,
        url: &str,
    ) -> Result<Option<(PodcastFeed, (String, String))>, &'static str> {
        let (etag, modified) = p.map(|p| (p.etag.as_str(), p.modified.as_str())).unwrap_or_default();
        let headers = [
            ("If-None-Match", etag),
            ("If-Modified-Since", modified),
            ("Accept", "application/rss+xml, application/xml, text/xml, */*;q=0.5"),
        ];
        let asked = async {
            let response = self.get(url, &headers).await?;
            if p.is_some() && response.status() == StatusCode::NOT_MODIFIED {
                return Ok(None);
            }
            if response.status() != StatusCode::OK {
                return Err(refused(response.status()));
            }
            let said =
                |name: &str| response.header(name).filter(|v| v.len() <= 500).map(str::to_owned).unwrap_or_default();
            let mark = (said("etag"), said("last-modified"));
            let bytes = response.read_all(MAX_FEED).await.map_err(|e| why(&e))?;
            Ok(Some((bytes, mark)))
        };
        let answer = tokio::time::timeout(FEED_WITHIN, asked).await.map_err(|_| why(&NetError::Timeout))??;
        let Some((bytes, mark)) = answer else { return Ok(None) };
        let feed = tokio::task::spawn_blocking(move || wms_library::read_feed(&bytes)).await.ok().flatten();
        let feed = feed.ok_or(
            "That address isn't a podcast's feed. Look for “RSS” or “feed” on the podcast's own site and paste the \
             address it leads to.",
        )?;
        Ok(Some((feed, mark)))
    }

    fn turn(locks: &Locks, id: i64) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = locks.lock().unwrap_or_else(PoisonError::into_inner);
        // Those nobody holds are let go, so the list is no longer than what is under way.
        locks.retain(|_, l| Arc::strong_count(l) > 1);
        Arc::clone(locks.entry(id).or_default())
    }

    /// Fetches an episode's sound into a file.
    async fn fetch(&self, source: &EpisodeSource) -> Result<PathBuf, &'static str> {
        const NO_ROOM: &str = "There isn't enough free space on the server's disk to keep the episode.";
        const NOT_WRITTEN: &str = "The episode couldn't be written to the server's disk.";
        tokio::fs::create_dir_all(&self.dir).await.map_err(|_| NOT_WRITTEN)?;
        let response = self.sound(&source.url, None).await?;
        if response.status() != StatusCode::OK {
            return Err(refused(response.status()));
        }
        // A page that says sorry isn't an episode.
        if response.header("content-type").is_some_and(|t| t.trim_start().to_lowercase().starts_with("text/")) {
            return Err("The podcast's site sent a page instead of the episode.");
        }
        let (length, free) = (response.content_length(), wms_play::convert::engine::free_bytes(&self.dir));
        if length.is_some_and(|n| n > MAX_EPISODE) {
            return Err(why(&NetError::TooLarge));
        }
        let room = free.map_or(MAX_EPISODE, |f| f.saturating_sub(LEFT_FREE)).min(MAX_EPISODE);
        if room == 0 || length.is_some_and(|n| n > room) {
            return Err(NO_ROOM);
        }
        let path = self.dir.join(format!("{}.{}", source.item, ending(source)));
        let part = self.dir.join(format!("{}.part", source.item));
        let written = async {
            let mut file = tokio::fs::File::create(&part).await.map_err(|_| NOT_WRITTEN)?;
            let mut body = response.into_body().limit(room);
            let mut got = 0u64;
            while let Some(piece) = body.chunk().await.map_err(|e| why(&e))? {
                file.write_all(&piece).await.map_err(|_| NOT_WRITTEN)?;
                got += piece.len() as u64;
            }
            if got == 0 || length.is_some_and(|n| n != got) {
                return Err("The podcast's site stopped before the end of the episode.");
            }
            file.flush().await.map_err(|_| NOT_WRITTEN)?;
            drop(file);
            tokio::fs::rename(&part, &path).await.map_err(|_| NOT_WRITTEN)
        };
        if let Err(why) = written.await {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(why);
        }
        Ok(path)
    }
}

/// One podcast of the directory's answer.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    #[serde(default)]
    collection_name: String,
    #[serde(default)]
    artist_name: String,
    #[serde(default)]
    feed_url: String,
    #[serde(default)]
    artwork_url600: String,
}

#[derive(Debug, Deserialize)]
struct Listing {
    #[serde(default)]
    results: Vec<Listed>,
}

/// Finds podcasts by name, for the page an administrator follows them from.
#[derive(Debug)]
pub(crate) struct Directory {
    pub(crate) podcasts: Arc<Podcasts>,
    pub(crate) scan: Arc<crate::scan::Scan>,
}

impl wms_library_screens::PodcastFinder for Directory {
    fn find<'a>(
        &'a self,
        account: i64,
        words: String,
    ) -> wms_screens::BoxFuture<'a, Result<Vec<wms_library_screens::FoundPodcast>, String>> {
        Box::pin(async move {
            let looked = &self.scan.shared.work.wishes;
            if !looked.may_look(account, std::time::Instant::now()) {
                return Err("That was a lot of looking. Wait a minute, then go on.".into());
            }
            let term: String = words.bytes().map(|b| format!("%{b:02X}")).collect();
            let asked = async {
                let answer = self.podcasts.get(&format!("{DIRECTORY}{term}"), &[]).await?;
                if !answer.status().is_success() {
                    return Err("the directory refused");
                }
                let bytes = answer.read_all(2 << 20).await.map_err(|_| "the directory stopped halfway")?;
                serde_json::from_slice::<Listing>(&bytes).map_err(|_| "the directory sent something else")
            };
            let answer = match tokio::time::timeout(Duration::from_secs(8), asked).await {
                Ok(answer) => answer,
                Err(_) => Err("the directory took too long"),
            };
            let answer = answer.map_err(|why| {
                tracing::warn!(cat = "podcasts", why, "podcasts couldn't be looked up by name");
                "The podcast directory can't be reached now. You can still paste a feed's address below.".to_owned()
            })?;
            let found = answer.results.into_iter();
            let found = found
                .filter(|f| !f.collection_name.trim().is_empty())
                .filter_map(|f| {
                    let url = feed_address(&f.feed_url)?;
                    let picture = Some(f.artwork_url600.as_str()).filter(|p| p.starts_with("https://"));
                    let token = picture.and_then(|p| looked.keep(account, p));
                    Some(wms_library_screens::FoundPodcast {
                        title: f.collection_name,
                        author: f.artist_name,
                        url,
                        picture: token.map(|t| format!("/api/v2/pictures/wish-{t}")).unwrap_or_default(),
                    })
                })
                .collect();
            Ok(found)
        })
    }
}

fn wrong_url(words: &str) -> Problem {
    library_problem(wms_library::Error::invalid("url", words))
}

fn far_away(words: &str) -> Problem {
    Problem::new(StatusCode::BAD_GATEWAY, "podcast_site", "The podcast's site didn't help").detail(words)
}

impl App {
    /// Lets podcasts come from these addresses; for tests, whose sites are on this computer.
    #[doc(hidden)]
    #[must_use]
    pub fn podcasts_from(self, allow: fn(IpAddr) -> bool) -> App {
        let podcasts = Arc::new(Podcasts::reaching(self.podcasts.dir.clone(), allow));
        App { podcasts, ..self }
    }

    /// Follows a podcast by the address of its feed. The page or the route made sure an administrator asks.
    pub(crate) async fn follow(&self, viewer: &Viewer, library: i64, url: &str, keep: i64) -> Result<Podcast, Problem> {
        let known = self.library.podcasts(viewer, library).await.map_err(library_problem)?;
        let invalid = || Problem::from(Invalid::new("/url", "isn't a web address"));
        let url = feed_address(url).ok_or_else(|| {
            if url.trim().is_empty() {
                invalid()
            } else {
                wrong_url("That isn't a web address. It starts with https://.")
            }
        })?;
        if known.iter().any(|p| p.url == url) {
            return Err(wrong_url("You already follow this podcast."));
        }
        let (feed, mark) = self.podcasts.feed(None, &url).await.map_err(wrong_url)?.ok_or_else(invalid)?;
        let (title, author) = (feed.title.clone(), feed.author.clone());
        let made = self.library.follow_podcast(viewer, library, url, title, author, keep);
        let p = made.await.map_err(library_problem)?;
        self.put_feed(&p, feed, mark).await.map_err(library_problem)?;
        self.fetch_what_is_due(p.id);
        self.library.podcast(viewer, p.id).await.map_err(library_problem)
    }

    async fn put_feed(
        &self,
        p: &Podcast,
        feed: PodcastFeed,
        mark: (String, String),
    ) -> Result<Vec<i64>, wms_library::Error> {
        let picture = match &feed.image {
            Some(url) if self.library.podcast_lacks_picture(p.id).await? => self.scan.fetch_picture(url).await,
            _ => None,
        };
        self.library.take_feed(p.id, feed, picture, mark).await
    }

    /// Looks at a podcast's feed for new episodes, and notes what came of it.
    pub(crate) async fn look_at_podcast(&self, p: &Podcast) -> Result<(), wms_library::Error> {
        let lock = Podcasts::turn(&self.podcasts.feeds, p.id);
        let _turn = lock.lock().await;
        match self.podcasts.feed(Some(p), &p.url).await {
            Ok(Some((feed, mark))) => {
                self.put_feed(p, feed, mark).await?;
            }
            Ok(None) => self.library.podcast_looked_at(p.id, String::new()).await?,
            Err(words) => self.library.podcast_looked_at(p.id, words.to_owned()).await?,
        }
        self.fetch_what_is_due(p.id);
        Ok(())
    }

    /// Fetches, in the background, the newest episodes that should be on the disk, and lets go of older ones.
    pub(crate) fn fetch_what_is_due(&self, podcast: i64) {
        let app = self.clone();
        tokio::spawn(async move {
            let Ok((wanted, spare)) = app.library.podcast_files_due(podcast).await else { return };
            for (item, path) in spare {
                app.let_go_of(item, Path::new(&path)).await;
            }
            for source in wanted {
                if let Err(why) = app.fetch_episode(source, false).await {
                    tracing::info!(cat = "podcasts", podcast, why, "an episode couldn't be kept on the disk");
                    // The next look tries again.
                    return;
                }
            }
        });
    }

    async fn let_go_of(&self, item: i64, path: &Path) {
        // Only what this server fetched itself is ever removed.
        if path.parent() == Some(self.podcasts.dir.as_path()) && self.library.episode_let_go(item).await.is_ok() {
            let _ = tokio::fs::remove_file(path).await;
        }
    }

    /// Has an episode's file on the disk. Work that somebody stopped waiting for goes on.
    fn fetch_episode(
        &self,
        source: EpisodeSource,
        by_hand: bool,
    ) -> impl Future<Output = Result<(), &'static str>> + use<> {
        let app = self.clone();
        let work = tokio::spawn(async move {
            let lock = Podcasts::turn(&app.podcasts.episodes, source.item);
            let _turn = lock.lock().await;
            let path = app.podcasts.dir.join(format!("{}.{}", source.item, ending(&source)));
            let here = app.library.episode_files().await.unwrap_or_default();
            if !(here.contains(path.to_string_lossy().as_ref()) && path.is_file()) {
                let _room = app.podcasts.room.acquire().await;
                app.podcasts.fetch(&source).await?;
            }
            let about = tokio::fs::metadata(&path).await.map_err(|_| "The episode's file is gone again.")?;
            let changed = about.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok());
            let info = match app.engine.get() {
                Some(engine) => engine.tools.probe(&path).await.ok(),
                None => None,
            };
            let noted = app.library.episode_kept(
                source.item,
                path.to_string_lossy().into_owned(),
                i64::try_from(about.len()).unwrap_or(i64::MAX),
                changed.and_then(|c| i64::try_from(c.as_nanos()).ok()).unwrap_or_default(),
                info,
                by_hand,
            );
            if noted.await.is_err() {
                // The episode went while it was fetched.
                let _ = tokio::fs::remove_file(&path).await;
                return Err("The episode isn't in the library any more.");
            }
            Ok(())
        });
        async move { work.await.unwrap_or(Err("The episode couldn't be fetched.")) }
    }

    /// Whether a title has no file here and plays from a podcast's site. The caller made sure the person may see it.
    pub(crate) async fn far_episode(
        &self,
        item: i64,
        files: &[wms_library::MediaFile],
    ) -> Result<Option<EpisodeSource>, Problem> {
        if let Some(file) = files.first() {
            // A file that was fetched and went since, as after a restore, is fetched again when it is wanted.
            if file.path.parent() != Some(self.podcasts.dir.as_path()) || file.path.is_file() {
                return Ok(None);
            }
            self.library.episode_let_go(item).await.map_err(library_problem)?;
        }
        self.library.episode_source(item).await.map_err(library_problem)
    }

    /// Where the sound of an episode plays from, when it can go out as its site has it.
    pub(crate) fn far_sound(source: &EpisodeSource) -> Option<FarSound> {
        Some(FarSound { url: source.url.clone(), mime: known_sound(source)? })
    }

    /// Has an episode's file on the disk for somebody who waits for it.
    pub(crate) async fn bring_episode(&self, source: EpisodeSource) -> Result<(), Problem> {
        match tokio::time::timeout(WAIT_FOR_FILE, self.fetch_episode(source, false)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(words)) => Err(far_away(words)),
            Err(_) => Err(Problem::new(StatusCode::SERVICE_UNAVAILABLE, "episode_coming", "The episode is on its way")
                .detail("This server is still fetching it. Try again in a minute.")),
        }
    }

    /// Has the file of a podcast's episode here before it is copied to a device. Anything else is left alone.
    pub(crate) async fn bring_if_far(&self, viewer: &Viewer, item: i64) -> Result<(), Problem> {
        let files = self.library.media_files(viewer, item).await.map_err(library_problem)?;
        match self.far_episode(item, &files).await? {
            Some(source) => self.bring_episode(source).await,
            None => Ok(()),
        }
    }

    /// Keeps an episode on the disk because an administrator says so. It is fetched in the background.
    ///
    /// Waits a while for the file, so that what went wrong can be said. False: it is still being fetched.
    pub(crate) async fn keep_one(&self, viewer: &Viewer, item: i64) -> Result<bool, Problem> {
        crate::may_use(wms_api::Auth::Admin, Some(viewer))?;
        self.library.item(viewer, item).await.map_err(library_problem)?;
        let source = self.library.episode_source(item).await.map_err(library_problem)?;
        let work = self.fetch_episode(source.ok_or_else(Problem::not_found)?, true);
        match tokio::time::timeout(PATIENCE, work).await {
            Ok(Ok(())) => Ok(true),
            Ok(Err(why)) => {
                Err(Problem::new(StatusCode::BAD_GATEWAY, "not_fetched", "The episode couldn't be fetched").detail(why))
            }
            Err(_) => Ok(false),
        }
    }

    /// Takes an episode off the disk because an administrator says so.
    pub(crate) async fn drop_one(&self, viewer: &Viewer, item: i64) -> Result<(), Problem> {
        crate::may_use(wms_api::Auth::Admin, Some(viewer))?;
        let files = self.library.media_files(viewer, item).await.map_err(library_problem)?;
        if self.library.episode_source(item).await.map_err(library_problem)?.is_none() {
            return Err(Problem::not_found());
        }
        if let Some(file) = files.first() {
            self.let_go_of(item, &file.path).await;
        }
        Ok(())
    }

    /// Looks at the feeds of the podcasts followed, for as long as the server runs: each every two hours, one after
    /// another, and not while somebody plays something.
    pub async fn follow_podcasts(self) {
        let mut every = tokio::time::interval(LOOK_EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // Not while the server starts.
        every.tick().await;
        self.sweep_podcasts().await;
        loop {
            every.tick().await;
            if self.core.playing_now() > 0 {
                continue;
            }
            for p in self.library.podcasts_due().await.unwrap_or_default() {
                if let Err(error) = self.look_at_podcast(&p).await {
                    tracing::warn!(cat = "podcasts", podcast = p.id, %error, "a podcast couldn't be looked at");
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            self.sweep_podcasts().await;
        }
    }

    /// Removes files whose episodes are gone, and what a fetch that was cut short left.
    async fn sweep_podcasts(&self) {
        let Ok(mut dir) = tokio::fs::read_dir(&self.podcasts.dir).await else { return };
        let mut old = Vec::new();
        while let Ok(Some(entry)) = dir.next_entry().await {
            let age = entry.metadata().await.ok().and_then(|m| m.modified().ok()?.elapsed().ok());
            if age.is_some_and(|age| age > LEFT_BEHIND) {
                old.push(entry.path());
            }
        }
        let Ok(wanted) = self.library.episode_files().await else { return };
        for path in old {
            // Only names this server gives: a number, and an ending.
            let own = path.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.parse::<i64>().is_ok());
            if own && !wanted.contains(path.to_string_lossy().as_ref()) {
                let _ = tokio::fs::remove_file(path).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_read_as_people_paste_it_and_only_when_it_is_on_the_web() {
        let good = |t: &str| feed_address(t);
        assert_eq!(good(" feed://cast.example/a.xml ").as_deref(), Some("https://cast.example/a.xml"));
        assert_eq!(good("cast.example/a.xml").as_deref(), Some("https://cast.example/a.xml"));
        assert_eq!(good("http://cast.example/a").as_deref(), Some("http://cast.example/a"));
        for bad in ["", "hello", "two words.example", "file:///etc/hosts", "ftp://cast.example/a"] {
            assert_eq!(good(bad), None, "{bad}");
        }
    }

    #[tokio::test]
    async fn an_address_in_the_house_is_never_asked() {
        let podcasts = Podcasts::new(PathBuf::from("nowhere"));
        for url in ["http://127.0.0.1:9/", "http://192.168.1.1/feed", "http://[::1]:9/", "http://169.254.169.254/"] {
            let answer = podcasts.feed(None, url).await;
            assert_eq!(answer.err(), Some(why(&NetError::AddressRefused)), "{url}");
        }
    }

    #[test]
    fn what_an_episode_is_comes_from_the_feed_and_then_from_its_name() {
        let of = |mime: &str, url: &str| EpisodeSource {
            item: 1,
            url: url.into(),
            mime: mime.into(),
            size: 0,
            runtime_ms: None,
        };
        assert_eq!(known_sound(&of("audio/mp3", "https://a.example/x")), Some("audio/mpeg"));
        assert_eq!(known_sound(&of("", "https://a.example/x.M4A?token=1")), Some("audio/mp4"));
        assert_eq!(known_sound(&of("text/html", "https://a.example/x")), None);
        assert_eq!(ending(&of("audio/ogg", "https://a.example/x")), "ogg");
        assert!(App::far_sound(&of("audio/mpeg", "https://a.example/x")).expect("a source").facts().is_some());
    }
}
