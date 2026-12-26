// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What looks after the libraries' files: the scan job, what a scan hands to describing, and the check of sidecar
//! files that runs on its own.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use wms_core::Core;
use wms_library::{
    DescribeSettings, Ffmpeg, ItemKind, Library, PictureStore, ScanConfig, ScanHooks, Scanner, Sources, SuggestStatus,
};
use wms_media::{Locate, Tools};
use wms_metadata::{Config, Fetch, HttpFetch, Secret};
use wms_pictures::ImageCache;
use wms_words::{counted, isolate};

use crate::internet::LogoService;

/// Formats of the files beside the media, by name.
pub(crate) type Formats = Mutex<std::collections::HashSet<&'static str>>;

/// What runs in the background after a scan, and what is being run now.
#[derive(Default)]
pub(crate) struct Work {
    /// Libraries waiting to be listened to for credits.
    credits: Mutex<Vec<i64>>,
    /// Whether the credits search has a task.
    credits_running: AtomicBool,
    /// Music libraries whose new songs wait to be measured.
    loudness: Mutex<Vec<i64>>,
    /// Whether measuring has a task.
    loudness_running: AtomicBool,
    /// The one run of listening to episodes there can be.
    pub(crate) listening: AtomicBool,
    /// Libraries being watched for new files to convert, one watch each.
    converting: Mutex<std::collections::HashSet<i64>>,
    /// The search for suggested matches: the one under way, or the last one.
    suggesting: Mutex<Suggesting>,
    /// Whether the services are being asked which titles they list.
    pub(crate) listing: AtomicBool,
    /// The formats being converted to or from now, one run each.
    pub(crate) formats: Arc<Formats>,
    /// What the metadata services remember between two uses: sign-ins, when each may be asked again, and answers.
    kept: Arc<wms_metadata::Kept>,
    /// What people wishing for a title have looked up.
    pub(crate) wishes: crate::wish_lookup::Looked,
    /// A round of matching songs with music videos is waiting its turn: one waiting round sees every scan.
    music_queued: AtomicBool,
    /// One round of matching at a time.
    music_round: tokio::sync::Mutex<()>,
    /// The server is stopping.
    pub(crate) stop: Arc<AtomicBool>,
}

/// How the search for suggested matches is.
#[derive(Default)]
pub(crate) struct Suggesting {
    /// What ends the run early; there while a run is under way.
    pub(crate) stop: Option<Arc<AtomicBool>>,
    pub(crate) status: SuggestStatus,
}

impl Work {
    pub(crate) fn suggesting(&self) -> std::sync::MutexGuard<'_, Suggesting> {
        self.suggesting.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn stop_suggesting(&self) {
        if let Some(stop) = &self.suggesting().stop {
            stop.store(true, Ordering::SeqCst);
        }
    }
}

/// The one turn of looking for suggested matches. Dropping it says the run is over, however it ended.
pub(crate) struct SuggestTurn(pub(crate) Arc<Shared>);

impl SuggestTurn {
    /// The turn and what stops the run; `None` while another run has it.
    pub(crate) fn take(shared: &Arc<Shared>, library: Option<i64>) -> Option<(SuggestTurn, Arc<AtomicBool>)> {
        let mut run = shared.work.suggesting();
        if run.stop.is_some() {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        run.stop = Some(Arc::clone(&stop));
        run.status = SuggestStatus { running: true, library, ..SuggestStatus::default() };
        drop(run);
        Some((SuggestTurn(Arc::clone(shared)), stop))
    }
}

impl Drop for SuggestTurn {
    fn drop(&mut self) {
        self.0.work.suggesting().stop = None;
    }
}

/// What a scan's hooks and the routes both need.
pub(crate) struct Shared {
    core: Core,
    library: Library,
    fetch: Arc<dyn Fetch>,
    pub(crate) images: ImageCache,
    /// Turns at asking modules to describe what they took.
    describing: tokio::sync::Semaphore,
    base: Config,
    ffmpeg: Option<Ffmpeg>,
    pub(crate) tools: Option<Tools>,
    /// The logo service, once the app has made it: a scan ending tells it to look for the logos it now knows names of.
    logos: OnceLock<Arc<LogoService>>,
    /// The pictures served; a scan ending trims what they made to its limits.
    pictures: Arc<PictureStore>,
    /// Copies for devices: a scan ending takes away those of titles that are gone.
    offline: Arc<crate::offline::Offline>,
    /// Whether people are being served; set by the server once it knows (LIB-009).
    busy: Arc<OnceLock<Busy>>,
    /// Whether batches run one at a time, once the server says.
    alone: Arc<OnceLock<Busy>>,
    /// The installed modules, once the server gives them: some scan kinds of library.
    modules: Arc<OnceLock<wms_modules::Modules>>,
    /// Where people are told things, once the server gives it.
    notes: OnceLock<wms_notify::Notifications>,
    /// What runs after a scan, one at a time.
    pub(crate) work: Work,
    /// The metadata folder, and what is running in it.
    pub(crate) meta: crate::api::Meta,
    pub(crate) meta_dir: std::path::PathBuf,
    /// What converts while something plays, once there is one: it has tried this machine's hardware encoders.
    pub(crate) playing: OnceLock<Arc<OnceLock<Arc<crate::play::Engine>>>>,
    /// What converts files by itself after a scan, made when the first run needs it.
    pub(crate) convert: tokio::sync::OnceCell<(Arc<wms_play::convert::engine::Engine>, Arc<wms_library::ConvertHooks>)>,
}

impl Shared {
    /// What a listening run is told: stop when the server does or the run's own task is cancelled, and wait for people
    /// being served.
    pub(crate) fn listening(self: &Arc<Self>, progress: &wms_core::Progress) -> wms_library::Listening {
        let asked = Arc::clone(&self.busy);
        let (shared, progress) = (Arc::clone(self), progress.clone());
        wms_library::Listening {
            stop: Arc::new(move || shared.work.stop.load(Ordering::SeqCst) || progress.check().is_err()),
            busy: Arc::new(move || asked.get().is_some_and(|busy| busy())),
        }
    }

    /// Takes the one turn of listening, waiting while another run has it. `false` when the server is stopping.
    pub(crate) async fn take_listening(&self) -> bool {
        loop {
            if self.work.stop.load(Ordering::SeqCst) {
                return false;
            }
            if self.work.listening.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
        }
    }

    /// The engine that converts files, and the hooks it talks to the server through; made on first use. What a restart cut
    /// short is put right then, before anything new can start.
    pub(crate) async fn convert_engine(
        self: &Arc<Self>,
    ) -> Option<&(Arc<wms_play::convert::engine::Engine>, Arc<wms_library::ConvertHooks>)> {
        let tools = self.tools.clone()?;
        self.convert
            .get_or_init(|| async {
                if let Err(error) = self.library.convert_recover().await {
                    tracing::warn!(%error, "conversions that were cut short couldn't be put right");
                }
                let asked = Arc::clone(&self.busy);
                let hooks = Arc::new(wms_library::ConvertHooks::new(move || asked.get().is_some_and(|busy| busy())));
                let settings = self.library.convert_settings().await.unwrap_or_default();
                let engine = Arc::new(wms_play::convert::engine::Engine::new(tools, None, hooks.clone(), settings));
                (engine, hooks)
            })
            .await
            .into()
    }

    /// The engine, told which hardware encoders the owner chose and work here.
    pub(crate) async fn convert_ready(
        self: &Arc<Self>,
    ) -> Option<&(Arc<wms_play::convert::engine::Engine>, Arc<wms_library::ConvertHooks>)> {
        let ready = self.convert_engine().await?;
        let chosen = self.core.settings().await.map(|s| s.hw_encoders).unwrap_or_default();
        let works = self.playing.get().and_then(|p| p.get()).map(|p| p.working_encoders()).unwrap_or_default();
        let chosen = chosen.split(',').map(str::trim).filter(|e| works.iter().any(|w| w == e));
        ready.0.set_hardware(chosen.map(str::to_owned).collect());
        Some(ready)
    }

    /// After a scan: watches the library's new files and converts them once they have stopped changing, when its rule
    /// says to (LIB2-108). One watch for each library at a time; it ends when nothing is left to wait for.
    pub(crate) fn convert_after_scan(self: &Arc<Self>, library: i64) {
        if self.tools.is_none() {
            return;
        }
        if !self.work.converting.lock().is_ok_and(|mut l| l.insert(library)) {
            return; // the watch that's there looks at the whole library again on every tick
        }
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let run = async {
                let save = this.core.settings().await.map(|s| s.save_metadata).unwrap_or(false);
                let Some((engine, hooks)) = this.convert_ready().await else { return };
                match this.library.auto_convert(engine, hooks, library, save, &this.work.stop).await {
                    Ok(Some(run)) => tracing::info!(library, run = run.id, "{}", run.summary.words(false)),
                    Ok(None) => {}
                    Err(error) => tracing::warn!(library, %error, "automatic conversion couldn't run"),
                }
            };
            run.await;
            if let Ok(mut l) = this.work.converting.lock() {
                l.remove(&library);
            }
        });
    }

    /// Everyone who is told what is new, as things are now. Guests, whose profile is for anyone passing through, are told
    /// nothing.
    async fn listeners(&self) -> Result<Vec<(i64, wms_core::Viewer)>, String> {
        let people = self.library.everyone().await.map_err(|e| e.to_string())?;
        let mut viewers = Vec::new();
        for (id, role) in people {
            if role != "guest"
                && let Some(viewer) = self.core.viewer_for(id).await.map_err(|e| e.to_string())?
            {
                viewers.push((id, viewer));
            }
        }
        Ok(viewers)
    }

    /// Tells everyone of the films, albums, books and videos a scan added that they may open.
    async fn tell_of_titles(&self, library: i64, after: i64) -> Result<(), String> {
        let Some(notes) = self.notes.get() else { return Ok(()) };
        let found = self.library.new_titles(library, after).await.map_err(|e| e.to_string())?;
        let Some((newest, ..)) = found.first().cloned() else { return Ok(()) };
        let name = self.library.name_of(library).await.map_err(|e| e.to_string())?;
        let ids: Vec<i64> = found.iter().map(|(id, ..)| *id).collect();
        let kind = found.iter().skip(1).all(|(_, k, _)| *k == found[0].1).then_some(found[0].1);
        let say = move |n: i64| -> (String, String) {
            let (n, place) = (u64::try_from(n).unwrap_or_default(), isolate(&name));
            let title = match kind {
                Some(ItemKind::Movie) => {
                    counted(&format!("{{count}} new movie in {place}"), &format!("{{count}} new movies in {place}"), n)
                }
                Some(ItemKind::Album) => {
                    counted(&format!("{{count}} new album in {place}"), &format!("{{count}} new albums in {place}"), n)
                }
                Some(ItemKind::Book | ItemKind::Comic) => {
                    counted(&format!("{{count}} new book in {place}"), &format!("{{count}} new books in {place}"), n)
                }
                _ => {
                    counted(&format!("{{count}} new title in {place}"), &format!("{{count}} new titles in {place}"), n)
                }
            };
            (title, String::new())
        };
        for (id, viewer) in self.listeners().await? {
            let seen = self.library.allowed(&viewer.limits, ids.clone()).await.map_err(|e| e.to_string())?;
            let mine: Vec<_> = found.iter().zip(seen).filter(|(_, seen)| *seen).map(|(title, _)| title).collect();
            let Some((first, _, title)) = mine.first() else { continue };
            let count = i64::try_from(mine.len()).unwrap_or(i64::MAX);
            let mut note = wms_notify::Note::new(wms_notify::Kind::Titles, say(count).0);
            note.count = count;
            note.link = format!("/library/{library}");
            if count == 1 {
                let of = isolate(title);
                note.title = format!("New: {of}");
                note.item = *first;
                note.link = format!("/item/{first}");
            } else if viewer.limits.is_none() {
                // Names only for those from whom nothing is ever hidden later.
                note.body = mine.iter().take(3).map(|(_, _, t)| isolate(t)).collect::<Vec<_>>().join(", ");
            }
            let kinds = kind.map_or("titles", ItemKind::word);
            let join = wms_notify::Join::several(format!("titles:{library}:{kinds}"), say.clone());
            let about = format!("titles:{library}:{newest}");
            notes.send_joined(&[id], note, &about, Some(join)).await.map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Tells everyone who may open a show of the episodes a scan added to it.
    async fn tell_of_episodes(&self, library: i64, after: i64) -> Result<(), String> {
        let Some(notes) = self.notes.get() else { return Ok(()) };
        let found = self.library.new_episodes(library, after).await.map_err(|e| e.to_string())?;
        if found.is_empty() {
            return Ok(());
        }
        let viewers = self.listeners().await?;
        for show in found {
            let mut to = Vec::new();
            for (id, viewer) in &viewers {
                if self.library.may_open(viewer, show.show).await.map_err(|e| e.to_string())? {
                    to.push(*id);
                }
            }
            let of = isolate(&show.title);
            let say = move |n: i64| -> (String, String) {
                let n = u64::try_from(n).unwrap_or_default();
                let (one, many) = (format!("{{count}} new episode of {of}"), format!("{{count}} new episodes of {of}"));
                (counted(&one, &many, n), String::new())
            };
            let title =
                if show.count == 1 { format!("New episode of {}", isolate(&show.title)) } else { say(show.count).0 };
            let mut note = wms_notify::Note::new(wms_notify::Kind::Episodes, title);
            note.count = show.count;
            if show.count == 1 {
                note.item = show.last;
                note.body = match (show.season, show.episode) {
                    (Some(s), Some(e)) => format!("S{s} E{e} · {}", isolate(&show.name)),
                    _ => isolate(&show.name),
                };
            }
            note.link = format!("/show/{}", show.show);
            let about = format!("episodes:{}:{}", show.show, show.last);
            let join = wms_notify::Join::several(format!("episodes:{}", show.show), say);
            notes.send_joined(&to, note, &about, Some(join)).await.map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Ends the wishes whose title has come, and tells whoever asked. Only what a person may see counts as come.
    async fn grant_wishes(&self) -> Result<(), String> {
        let mut viewers = Vec::new();
        for (id, _) in self.library.everyone().await.map_err(|e| e.to_string())? {
            if let Some(viewer) = self.core.viewer_for(id).await.map_err(|e| e.to_string())? {
                viewers.push(viewer);
            }
        }
        for wish in self.library.grant_wishes(viewers).await.map_err(|e| e.to_string())? {
            let (Some(notes), Some(item)) = (self.notes.get(), wish.item) else { continue };
            let title = format!("{} is here", isolate(&wish.title));
            let mut note = wms_notify::Note::new(wms_notify::Kind::Requests, title);
            note.body = "You asked for it.".into();
            note.item = item;
            note.link = format!("/item/{item}");
            notes.send(&[wish.account], note, &format!("wish:{}", wish.id)).await.map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Tells the administrators that a scan failed, in the scan's own words.
    async fn tell_of_failure(&self, library: i64, why: &str) -> Result<(), String> {
        let Some(notes) = self.notes.get() else { return Ok(()) };
        let people = self.library.everyone().await.map_err(|e| e.to_string())?;
        let admins: Vec<i64> = people.into_iter().filter(|(_, role)| role == "admin").map(|(id, _)| id).collect();
        let name = self.library.name_of(library).await.map_err(|e| e.to_string())?;
        let mut note = wms_notify::Note::new(wms_notify::Kind::Scans, format!("The scan of {} failed", isolate(&name)));
        note.body = why.to_owned();
        note.link = format!("/manage/library/{library}");
        let about = format!("scan:{library}:{}", jiff::Timestamp::now().as_second());
        notes.send(&admins, note, &about).await.map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Ties songs to their music videos in the background after a scan of music or music videos (LIB-099).
    pub(crate) fn match_music_after_scan(self: &Arc<Self>, library: i64) {
        if self.work.music_queued.swap(true, Ordering::SeqCst) {
            return; // the round already waiting will see this scan too
        }
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let _turn = this.work.music_round.lock().await;
            this.work.music_queued.store(false, Ordering::SeqCst);
            match this.library.is_music_library(library).await {
                Ok(true) => match this.library.rematch_music().await {
                    Ok(m) => tracing::info!(tied = m.tied, suggested = m.suggested, "songs and music videos matched"),
                    Err(error) => tracing::warn!(%error, "couldn't match songs with music videos"),
                },
                Ok(false) => {}
                Err(error) => tracing::warn!(library, %error, "couldn't tell whether to match music"),
            }
        });
    }

    /// Queues a scanned library's new songs to be listened to for how loud they are, in the background and one at a
    /// time. Each is listened to once, and again only when its file changes.
    pub(crate) fn measure_music_after_scan(self: &Arc<Self>, library: i64) {
        let Some(tools) = &self.tools else { return };
        let ffmpeg = tools.ffmpeg.clone();
        if let Ok(mut queue) = self.work.loudness.lock()
            && !queue.contains(&library)
        {
            queue.push(library);
        }
        if self.work.loudness_running.swap(true, Ordering::SeqCst) {
            return;
        }
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let runner = Arc::clone(&this);
            let spec = wms_core::TaskSpec {
                quiet: true,
                can_pause: true,
                ..wms_core::TaskSpec::new("loudness", "Measuring how loud songs are")
            };
            let work = move |progress: wms_core::Progress| async move {
                let ended = runner.measure_waiting(&ffmpeg, &progress).await;
                if let Ok(mut queue) = runner.work.loudness.lock() {
                    queue.clear();
                }
                runner.work.loudness_running.store(false, Ordering::SeqCst);
                match ended {
                    Ok(_) if progress.check().is_err() => Err(wms_core::Unfinished::Cancelled),
                    Ok(n) => Ok(format!("{n} songs measured")),
                    Err(error) => {
                        tracing::warn!(%error, "measuring how loud songs are stopped");
                        Err(wms_core::Unfinished::Failed(error.to_string()))
                    }
                }
            };
            if let Err(error) = this.core.start_task(spec, work).await {
                tracing::debug!(%error, "songs aren't being measured as a task");
                this.work.loudness_running.store(false, Ordering::SeqCst);
            }
        });
    }

    async fn measure_waiting(
        self: &Arc<Self>,
        ffmpeg: &Path,
        progress: &wms_core::Progress,
    ) -> Result<u64, wms_library::Error> {
        let run = self.listening(progress);
        let mut measured = 0;
        loop {
            let next = self.work.loudness.lock().ok().and_then(|mut q| (!q.is_empty()).then(|| q.remove(0)));
            let Some(library) = next else { return Ok(measured) };
            let total = self.library.songs_to_measure(library).await?;
            let (mut after, mut done) = (0, 0u64);
            if total == 0 {
                continue;
            }
            loop {
                let count = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
                progress.report_count(count(done), count(total.max(done)), "songs");
                // Only one thing listens at a time: this lets episodes have a turn between a few songs.
                if (run.stop)() || !self.take_listening().await {
                    return Ok(measured);
                }
                let some = self.library.measure_songs(library, after, ffmpeg, &run).await;
                self.work.listening.store(false, Ordering::SeqCst);
                let Some((n, last)) = some? else { break };
                (after, done, measured) = (last, done + n, measured + n);
            }
        }
    }

    /// Queues a scanned library's new episodes to be listened to, in the background, one show at a time, so that
    /// "coming up next" can show over the end credits (LIB-123). Episodes whose credits a person or a file gave are
    /// left alone, and every episode is listened to once.
    pub(crate) fn find_credits_after_scan(self: &Arc<Self>, library: i64) {
        let Some(tools) = &self.tools else { return };
        let ffmpeg = tools.ffmpeg.clone();
        if let Ok(mut queue) = self.work.credits.lock() {
            if queue.contains(&library) {
                return;
            }
            queue.push(library);
        }
        if self.work.credits_running.swap(true, Ordering::SeqCst) {
            return;
        }
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let runner = Arc::clone(&this);
            let spec = wms_core::TaskSpec {
                quiet: true,
                can_pause: true,
                ..wms_core::TaskSpec::new("credits", "Finding credits after a scan")
            };
            let started = this
                .core
                .start_task(spec, move |progress| async move {
                    let mut heard = 0usize;
                    loop {
                        let next =
                            runner.work.credits.lock().ok().and_then(|mut q| (!q.is_empty()).then(|| q.remove(0)));
                        let Some(library) = next else { break };
                        if progress.check().is_err() {
                            if let Ok(mut q) = runner.work.credits.lock() {
                                q.clear();
                            }
                            runner.work.credits_running.store(false, Ordering::SeqCst);
                            return Err(wms_core::Unfinished::Cancelled);
                        }
                        if let Err(error) = runner.listen_to(library, &ffmpeg, &progress).await {
                            tracing::warn!(library, %error, "finding credits stopped");
                            if let Ok(mut q) = runner.work.credits.lock() {
                                q.clear();
                            }
                            runner.work.credits_running.store(false, Ordering::SeqCst);
                            return Err(wms_core::Unfinished::Failed(error.to_string()));
                        }
                        heard += 1;
                    }
                    runner.work.credits_running.store(false, Ordering::SeqCst);
                    Ok(format!("{heard} libraries listened to"))
                })
                .await;
            if let Err(error) = started {
                // Another task of this kind is running, or the task couldn't be kept: nothing is waiting on this one.
                tracing::debug!(%error, "credits aren't being looked for as a task");
                if let Ok(mut q) = this.work.credits.lock() {
                    q.clear();
                }
                this.work.credits_running.store(false, Ordering::SeqCst);
            }
        });
    }

    async fn listen_to(
        self: &Arc<Self>,
        library: i64,
        ffmpeg: &Path,
        progress: &wms_core::Progress,
    ) -> Result<(), wms_library::Error> {
        let run = self.listening(progress);
        let shows = self.library.shows_to_listen(library).await?;
        let total = i64::try_from(shows.len()).unwrap_or(i64::MAX);
        for (n, show) in shows.into_iter().enumerate() {
            // Told only when there is something to listen to, so a task that finds nothing leaves no history.
            progress.report_count(i64::try_from(n).unwrap_or(i64::MAX), total, "shows");
            if (run.stop)() || !self.take_listening().await {
                return Ok(());
            }
            let done = self.library.find_intros(show, None, ffmpeg.to_path_buf(), &run, &|| {}).await;
            self.work.listening.store(false, Ordering::SeqCst);
            done?;
        }
        Ok(())
    }

    /// Describing's way to the outside, with the keys and switches as the settings have them now.
    async fn sources(&self) -> Result<Sources, wms_core::Error> {
        let settings = self.core.settings().await?;
        let keys = self.core.metadata_keys().await?;
        let kept = self
            .core
            .stored(["tvmaze", "wikidata", "animeTitles", "metadataLanguage"].map(str::to_owned).into())
            .await?;
        let mut config = self.base.clone();
        switch(&mut config, &kept);
        config.rating_country = settings.rating_country.to_owned();
        let chosen = kept.get("metadataLanguage").filter(|code| !code.is_empty());
        config.language = chosen.map_or(settings.ui_language, String::as_str).to_owned();
        config.tmdb_key = keys.tmdb.map(Secret::new);
        config.tvdb = keys.tvdb.map(|key| (Secret::new(key), Secret::new(keys.tvdb_pin.unwrap_or_default())));
        config.agents = wms_metadata::agents::parse_agents(&self.core.metadata_agents().await?);
        let meta = wms_metadata::Sources::new(config, Arc::clone(&self.fetch))
            .with_watch_store(self.library.watch_store())
            .with_kept(Arc::clone(&self.work.kept));
        let meta = Arc::new(meta);
        let switches = DescribeSettings {
            save_metadata: settings.save_metadata,
            save_wittyinfo: settings.save_wittyinfo,
            no_poster: wms_pictures::NoPoster::parse(settings.no_poster),
        };
        let busy = Arc::clone(&self.busy);
        Ok(Sources::new(meta, Arc::clone(&self.fetch), self.images.clone())
            .with_settings(switches)
            .with_watched(Arc::new(move || busy.get().is_some_and(|busy| busy()))))
    }
}

/// Puts the switches of the free services, and the language anime is named in, as the settings have them.
fn switch(config: &mut wms_metadata::Config, kept: &std::collections::BTreeMap<String, String>) {
    let on = |key: &str, usual| kept.get(key).map_or(usual, |value| value == "1");
    (config.tvmaze_on, config.wikidata_on) = (on("tvmaze", config.tvmaze_on), on("wikidata", config.wikidata_on));
    if let Some(titles) = kept.get("animeTitles") {
        config.anime_titles = wms_metadata::config::TitleLang::parse(titles);
    }
}

/// The longest a module may take to say what one item is.
const DESCRIBE_TIME: Duration = Duration::from_secs(60);

/// Asks the modules that took these items what they are, in the background: one item at a time for each scan's batch
/// and two batches at once, so that the scan never waits for it. One item's failure is noted and the rest go on.
fn describe_by_modules(shared: &Arc<Shared>, library: i64, items: Vec<i64>) {
    let shared = Arc::clone(shared);
    tokio::spawn(async move {
        let Some(modules) = shared.modules.get() else { return };
        let Ok(_turn) = shared.describing.acquire().await else { return };
        ask_about_discs(&shared, modules, library, items.clone()).await;
        let taken = shared.library.module_items(library, items).await;
        let Ok(taken) = taken.inspect_err(|error| tracing::warn!(library, %error, "can't see what modules took"))
        else {
            return;
        };
        for t in taken {
            if let Err(error) = shared.library.mark_described(t.item, t.module.clone()).await {
                tracing::warn!(item = t.item, %error, "who describes a title couldn't be kept");
            }
            let ask = wms_modules::Describe {
                item: t.item.to_string(),
                library: library.to_string(),
                kind: t.kind,
                module_kind: t.module_kind,
                path: t.path,
            };
            match modules.describe(&t.module, &ask, DESCRIBE_TIME).await {
                Ok(Some(said)) => {
                    let said = wms_library::Description { title: said.title, year: said.year, fields: said.fields };
                    if let Err(error) = shared.library.apply_description(t.item, t.module.clone(), said).await {
                        tracing::warn!(item = t.item, %error, "what a module said of a title couldn't be kept");
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(item = t.item, module = %t.module, ?error, "a title couldn't be described")
                }
            }
        }
    });
}

/// Asks the modules that describe this kind of library about the discs the server identified itself, so the one that
/// plays such a disc can give it a route. What they say of the title isn't kept: the server has named it.
async fn ask_about_discs(shared: &Shared, modules: &wms_modules::Modules, library: i64, items: Vec<i64>) {
    let discs = shared.library.own_discs(library, items).await;
    let Ok((kind, discs)) = discs.inspect_err(|error| tracing::warn!(library, %error, "can't see the discs")) else {
        return;
    };
    let describers = modules.describers(&kind);
    for (item, disc, path) in discs {
        for module in &describers {
            if let Err(error) = shared.library.mark_described(item, module.clone()).await {
                tracing::warn!(item, %error, "who describes a title couldn't be kept");
                continue;
            }
            let ask = wms_modules::Describe {
                item: item.to_string(),
                library: library.to_string(),
                kind: disc.clone(),
                module_kind: None,
                path: path.clone(),
            };
            if let Err(error) = modules.describe(module, &ask, DESCRIBE_TIME).await {
                tracing::warn!(item, module = %module, ?error, "a disc couldn't be described")
            }
        }
    }
}

/// What a scan hands on: new titles to be identified and described, posters to be made, and the end of a scan.
/// Whatever is written beside the media follows the settings and the library being read-only, inside the library.
#[derive(Clone)]
struct Describing(Arc<Shared>);

impl ScanHooks for Describing {
    async fn describe(&self, library: i64, items: Vec<i64>, full: bool) {
        describe_by_modules(&self.0, library, items.clone());
        let Ok(sources) =
            self.0.sources().await.inspect_err(|e| tracing::warn!(error = %e, "describing has no sources"))
        else {
            return;
        };
        match self.0.library.describe_items(library, &items, full, &sources).await {
            Ok(report) => tracing::debug!(library, ?report, "described what a scan found"),
            Err(error) => tracing::warn!(library, %error, "what a scan found couldn't be described"),
        }
    }

    async fn pictures(&self, library: i64, items: Vec<i64>) {
        let Ok(sources) =
            self.0.sources().await.inspect_err(|e| tracing::warn!(error = %e, "describing has no sources"))
        else {
            return;
        };
        if let Err(error) = self.0.library.make_posters_of(library, items, &sources, self.0.ffmpeg.clone()).await {
            tracing::warn!(library, %error, "posters couldn't be made");
        }
    }

    async fn grown(&self, library: i64, after: i64) {
        if let Err(error) = self.0.tell_of_episodes(library, after).await {
            tracing::warn!(library, %error, "people couldn't be told of new episodes");
        }
        if let Err(error) = self.0.tell_of_titles(library, after).await {
            tracing::warn!(library, %error, "people couldn't be told of new titles");
        }
    }

    async fn finished(&self, library: i64) {
        if self.0.core.settings().await.is_ok_and(|s| s.find_credits) {
            self.0.find_credits_after_scan(library);
        }
        self.0.match_music_after_scan(library);
        if let Err(error) = self.0.grant_wishes().await {
            tracing::warn!(library, %error, "wishes couldn't be looked for");
        }
        // Years and covers for albums that have none, without holding the scan up: the service is asked slowly.
        let online = wms_library::Online::new(Arc::clone(&self.0.fetch), self.0.images.clone());
        let albums = self.0.library.clone();
        tokio::spawn(async move {
            // What is on this server first: beside the songs, then inside them.
            if let Err(error) = albums.find_album_covers(library).await {
                tracing::warn!(library, %error, "album covers couldn't be looked for");
            }
            if let Err(error) = albums.look_up_albums(library, &online).await {
                tracing::warn!(library, %error, "albums couldn't be looked up");
            }
        });
        self.0.measure_music_after_scan(library);
        self.0.convert_after_scan(library);
        if let Ok(sources) = self.0.sources().await {
            // Titles matched before credits were kept: a bounded batch each scan.
            let (shared, library_id) = (Arc::clone(&self.0), library);
            let spec =
                wms_core::TaskSpec { quiet: true, ..wms_core::TaskSpec::new("credits-fill", "Filling in credits") };
            let started = self
                .0
                .core
                .start_task(spec, move |progress| async move {
                    match shared.library.backfill_credits(library_id, &sources).await {
                        Ok(n) => {
                            if n > 0 {
                                let n = i64::try_from(n).unwrap_or(i64::MAX);
                                progress.report_count(n, n, "titles");
                            }
                            Ok(format!("{n} titles had their credits filled in"))
                        }
                        Err(error) => {
                            tracing::warn!(library = library_id, %error, "credits couldn't be filled in");
                            Err(wms_core::Unfinished::Failed(error.to_string()))
                        }
                    }
                })
                .await;
            if let Err(error) = started {
                tracing::debug!(library, %error, "credits aren't being filled in as a task");
            }
        }
        if let Err(error) = self.0.library.fix_stale_art(library).await {
            tracing::warn!(library, %error, "stale pictures couldn't be put right");
        }
        // What can be made again (small copies, stills, lists) is kept to its limits; artwork never is.
        let pictures = Arc::clone(&self.0.pictures);
        if let Ok(report) = tokio::task::spawn_blocking(move || pictures.trim()).await {
            tracing::debug!(library, ?report, "the picture caches were trimmed");
        }
        self.0.offline.forget_gone().await;
        if let Some(logos) = self.0.logos.get() {
            logos.after_scan();
        }
    }
}

/// FFmpeg run with some arguments, as describing wants it.
fn ffmpeg_of(tools: &Tools) -> Ffmpeg {
    let program = tools.ffmpeg.clone();
    Arc::new(move |args: &[String]| {
        let args: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
        let out = wms_media::proc::std_command(&program, &args)
            .map_err(|e| e.to_string())?
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            let said = String::from_utf8_lossy(&out.stderr);
            Err(said.lines().last().unwrap_or("FFmpeg failed").to_owned())
        }
    })
}

/// Tells whether anyone is being served right now.
pub type Busy = Arc<dyn Fn() -> bool + Send + Sync>;

/// What looks after the libraries' files.
pub struct Scan {
    /// Scans: one library listed at a time, then read and described in turns.
    pub scanner: Scanner,
    /// Watches the libraries' folders, and scans what changes (LIB-008).
    pub watch: wms_library::Watch,
    pub(crate) shared: Arc<Shared>,
    /// The pictures served, and the small copies and video stills made for them.
    pictures: Arc<PictureStore>,
    /// What looks artists and people up, keeping their pictures with the rest of the artwork.
    online: wms_library::Online,
    pub(crate) check: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// For tests: a check waits on this before it reads anything, so a test can hold one open.
    pub(crate) check_gate: Mutex<Option<Arc<tokio::sync::Notify>>>,
    /// For tests: a search for suggested matches waits on this before it begins, so a test can hold one open.
    pub(crate) suggest_gate: Mutex<Option<Arc<tokio::sync::Notify>>>,
    /// Copies for keeping on devices.
    offline: Arc<crate::offline::Offline>,
}

impl Scan {
    /// Looks one title up again, as what it now is: for a title whose kind changed.
    pub fn looking_again(&self) -> impl Fn(i64, i64) + Send + Sync + 'static {
        let shared = self.shared.clone();
        move |library, item| {
            let describing = Describing(shared.clone());
            tokio::spawn(async move { describing.describe(library, vec![item], true).await });
        }
    }

    /// A scan job that describes what it finds, asking the metadata services through `fetch`, with pictures kept
    /// under `metadata_dir`, and the files to edit by hand in the data folder. `base` is what the services' settings
    /// start from, before the keys in the settings.
    pub fn build(
        core: Core,
        library: Library,
        data_dir: &Path,
        metadata_dir: &Path,
        fetch: Arc<dyn Fetch>,
        tools: Option<Tools>,
        base: Config,
    ) -> Scan {
        let ffmpeg = tools.as_ref().map(ffmpeg_of);
        let offline = Arc::new(crate::offline::Offline::new(
            core.clone(),
            library.clone(),
            tools.clone(),
            metadata_dir.join("offline"),
        ));
        let images = ImageCache::new(metadata_dir);
        // Two pictures are made at once at most: each holds a decoded picture, which is a lot on a small machine.
        let pictures = Arc::new(PictureStore::new(metadata_dir.join("cache"), images.clone(), 2));
        let busy: Arc<OnceLock<Busy>> = Arc::new(OnceLock::new());
        let alone: Arc<OnceLock<Busy>> = Arc::new(OnceLock::new());
        let modules = Arc::new(OnceLock::new());
        let scanners = crate::scan_modules::ModuleScans::new(core.clone(), Arc::clone(&modules));
        let mut online = wms_library::Online::new(Arc::clone(&fetch), images.clone());
        online.ffmpeg = ffmpeg.clone();
        let shared = Arc::new(Shared {
            describing: tokio::sync::Semaphore::new(2),
            core,
            library: library.clone(),
            fetch,
            images,
            base,
            ffmpeg,
            tools: tools.clone(),
            logos: OnceLock::new(),
            pictures: Arc::clone(&pictures),
            offline: Arc::clone(&offline),
            busy: Arc::clone(&busy),
            alone: Arc::clone(&alone),
            modules,
            notes: OnceLock::new(),
            work: Work::default(),
            meta: crate::api::Meta::default(),
            // A person's own work: it is in the data folder, which backups and Repair look in, and never in a cache.
            meta_dir: data_dir.join(wms_scan::metafolder::folder::DIR_NAME),
            playing: OnceLock::new(),
            convert: tokio::sync::OnceCell::new(),
        });
        let asked = Arc::clone(&busy);
        let config = ScanConfig {
            tools,
            busy: Arc::new(move || asked.get().is_some_and(|busy| busy())),
            alone: Arc::new(move || alone.get().is_some_and(|alone| alone())),
            modules: Some(Arc::new(scanners)),
            ended: Arc::new({
                let shared = Arc::downgrade(&shared);
                move |library, ending| {
                    let (wms_library::Ending::Failed(why) | wms_library::Ending::Stuck(why)) = ending else { return };
                    let (Some(shared), why) = (shared.upgrade(), why.clone()) else { return };
                    tokio::spawn(async move {
                        if let Err(error) = shared.tell_of_failure(library, &why).await {
                            tracing::warn!(library, %error, "administrators couldn't be told that a scan failed");
                        }
                    });
                }
            }),
            ..ScanConfig::default()
        };
        let scanner = Scanner::new(library, Describing(Arc::clone(&shared)), config);
        let watch = wms_library::Watch::new(scanner.clone(), wms_library::WatchConfig::default());
        Scan {
            scanner,
            watch,
            shared,
            pictures,
            online,
            check: Mutex::new(None),
            check_gate: Mutex::new(None),
            suggest_gate: Mutex::new(None),
            offline,
        }
    }

    /// Says how to tell that people are being served; a scan waits a little while they are. The first answer stays.
    pub fn give_busy(&self, busy: Busy) {
        let _ = self.shared.busy.set(busy);
    }

    /// Says how to tell that batches are to run one at a time. The first answer stays.
    pub fn give_alone(&self, alone: Busy) {
        let _ = self.shared.alone.set(alone);
    }

    /// Says where people are told of new episodes and of scans that failed. The first one given stays.
    pub fn give_notes(&self, notes: wms_notify::Notifications) {
        self.shared.offline.give_notes(notes.clone());
        let _ = self.shared.notes.set(notes);
    }

    /// Lets the installed modules scan the kinds of library they say they do. The first ones given stay.
    pub(crate) fn give_modules(&self, modules: wms_modules::Modules) {
        let _ = self.shared.modules.set(modules);
    }

    /// What a server runs with: files read with the tools found where `find` says, and the metadata services reached
    /// through the guarded fetch.
    pub async fn for_server(core: Core, library: Library, data_dir: &Path, metadata_dir: &Path, find: Locate) -> Scan {
        let tools = Tools::locate(find).await.ok();
        let fetch: Arc<dyn Fetch> = match HttpFetch::new("WittyMediaServer") {
            Ok(fetch) => Arc::new(fetch),
            // Without a way out, describing finds nothing; scanning still works.
            Err(error) => {
                tracing::warn!(%error, "no way to reach the metadata services");
                Arc::new(wms_metadata::FixtureFetch::default())
            }
        };
        Scan::build(core, library, data_dir, metadata_dir, fetch, tools, Config::default())
    }

    /// Reads a file's details again with ffprobe. `None` when there is no ffprobe here.
    pub(crate) async fn probe(&self, path: &Path) -> Option<Result<wms_media::MediaInfo, String>> {
        let tools = self.shared.tools.as_ref()?;
        Some(tools.probe(path).await.map_err(|e| e.to_string()))
    }

    /// A picture at a web address, fetched through the guarded transport and kept in the image cache (`cache:NAME`).
    pub(crate) async fn fetch_picture(&self, url: &str) -> Option<String> {
        use wms_pictures::{MAX_PICTURE_BYTES, store_fetched, web_address};
        let url = web_address(url).ok()?;
        let req = wms_metadata::Request::get(url)
            .timeout(std::time::Duration::from_secs(20))
            .max_bytes(MAX_PICTURE_BYTES + 1);
        let res = self.shared.fetch.fetch(req).await.ok()?;
        if res.status != 200 {
            return None;
        }
        let (cache, body) = (self.shared.images.clone(), res.body);
        tokio::task::spawn_blocking(move || store_fetched(&cache, &body, true).ok().map(|p| p.reference))
            .await
            .ok()
            .flatten()
    }

    /// The pictures served: the image cache, small copies and video stills.
    pub(crate) fn pictures(&self) -> &PictureStore {
        &self.pictures
    }

    /// How artists and people are looked up.
    pub(crate) fn online(&self) -> &wms_library::Online {
        &self.online
    }

    /// The same, to take onto a blocking thread.
    pub(crate) fn pictures_handle(&self) -> Arc<PictureStore> {
        Arc::clone(&self.pictures)
    }

    /// Looks at copies being made this often, to see that somebody may still keep them; for tests.
    #[doc(hidden)]
    pub fn offline_looks_every(self, every: std::time::Duration) -> Scan {
        self.offline.look_every(every);
        self
    }

    /// What makes copies for devices.
    pub(crate) fn offline(&self) -> Arc<crate::offline::Offline> {
        Arc::clone(&self.offline)
    }

    /// Runs FFmpeg, when there is one here.
    pub(crate) fn ffmpeg(&self) -> Option<Ffmpeg> {
        self.shared.ffmpeg.clone()
    }

    pub(crate) fn give_logos(&self, logos: Arc<LogoService>) {
        // The first one stays: a test that swaps the internet makes a second.
        let _ = self.shared.logos.set(logos);
    }

    /// Describing's way to the outside, as the settings have it now.
    pub(crate) async fn sources(&self) -> Result<Sources, wms_core::Error> {
        self.shared.sources().await
    }

    /// Carries on the scans a restart cut short, and scans every library for changes every few hours, until the
    /// returned task is aborted.
    pub fn keep_going(&self) -> tokio::task::JoinHandle<()> {
        self.start_watching();
        self.keep_episodes();
        self.keep_holding();
        // Conversions a restart cut short are put right before anything new starts. Scans wait for that: it moves files.
        let (shared, scanner) = (Arc::clone(&self.shared), self.scanner.clone());
        tokio::spawn(async move {
            let _held = scanner.hold().await;
            shared.convert_engine().await;
        });
        self.scanner.keep_going(wms_library::RESCAN_EVERY)
    }

    /// Deletes what has been in the holding folder for its thirty days, looked at twice an hour.
    pub fn keep_holding(&self) {
        let shared = Arc::clone(&self.shared);
        tokio::spawn(async move {
            while !shared.work.stop.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_secs(30 * 60)).await;
                match shared.library.let_go_due().await {
                    Ok(0) => {}
                    Ok(titles) => tracing::info!(titles, "held titles were deleted, their time was up"),
                    Err(error) => tracing::warn!(%error, "the holding folder couldn't be looked at"),
                }
            }
        });
    }

    /// Asks for the episodes of the shows here, one show at a time with a rest after each, so that people can see what
    /// comes when. Each show has its turn once a day or less.
    pub fn keep_episodes(&self) {
        let shared = Arc::clone(&self.shared);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(120)).await;
            loop {
                let asked = async {
                    let Some(show) = shared.library.show_to_ask().await.map_err(|e| e.to_string())? else {
                        return Ok(false);
                    };
                    let sources = shared.sources().await.map_err(|e| e.to_string())?;
                    shared.library.ask_episodes(show, &sources).await.map_err(|e| e.to_string())?;
                    Ok::<_, String>(true)
                };
                let more = asked.await.unwrap_or_else(|error| {
                    tracing::warn!(%error, "the shows' episodes couldn't be asked for");
                    false
                });
                if shared.work.stop.load(Ordering::SeqCst) {
                    return;
                }
                tokio::time::sleep(if more { Duration::from_secs(5) } else { Duration::from_secs(30 * 60) }).await;
            }
        });
    }

    /// Starts watching the libraries' folders, on its own task: counting a big library's folders takes a moment.
    pub fn start_watching(&self) {
        let watch = self.watch.clone();
        tokio::spawn(async move {
            if let Err(error) = watch.start().await {
                tracing::warn!(%error, "the libraries' folders couldn't be watched; they are scanned every few hours");
            }
        });
    }

    /// Sets up the watches again after a library changed, on its own task.
    pub(crate) fn rewatch(&self) {
        let watch = self.watch.clone();
        tokio::spawn(async move {
            if let Err(error) = watch.refresh().await {
                tracing::warn!(%error, "the libraries' watches couldn't be set up again");
            }
        });
    }

    /// The server is stopping: scans end so that they carry on at the next start.
    pub fn stopping(&self) {
        self.shared.work.stop.store(true, Ordering::SeqCst);
        self.shared.work.stop_suggesting();
        self.watch.stop();
        self.scanner.stopping();
    }
}

impl std::fmt::Debug for Scan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Scan")
    }
}

/// Which libraries are being scanned, for the pages.
pub struct Scans(pub Arc<Scan>);

impl std::fmt::Debug for Scans {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Scans")
    }
}

impl wms_library_screens::Scanning for Scans {
    fn scanning(&self, library: i64) -> bool {
        self.0.scanner.running(library)
    }

    fn waits_for_module(&self, kind: wms_core::LibraryKind) -> wms_screens::BoxFuture<'_, bool> {
        Box::pin(self.0.scanner.waits_for_module(kind))
    }

    fn opened(&self, library: i64) -> Option<wms_library::Stage> {
        self.0.scanner.opened(library);
        self.0.scanner.stage(library)
    }
}

/// The logos the server keeps and whether it can take stills, for the pages.
pub struct PageArt(pub Arc<Scan>);

impl std::fmt::Debug for PageArt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PageArt")
    }
}

impl wms_library_screens::Art for PageArt {
    fn stills(&self) -> bool {
        self.0.ffmpeg().is_some()
    }

    fn logos<'a>(
        &'a self,
        kind: &'static str,
        names: Vec<String>,
    ) -> wms_screens::BoxFuture<'a, std::collections::HashMap<String, String>> {
        Box::pin(async move {
            let Some(service) = self.0.shared.logos.get() else { return Default::default() };
            let refs: Vec<_> =
                names.into_iter().map(|name| wms_pictures::logos::LogoRef { kind: kind.to_owned(), name }).collect();
            let Ok(found) = service.lookup(&refs, false).await else { return Default::default() };
            found.into_iter().filter(|g| g.has).map(|g| (g.name, format!("/api/v2/logos/{}/image", g.id))).collect()
        })
    }

    fn artist<'a>(
        &'a self,
        viewer: &'a wms_core::Viewer,
        artist: i64,
    ) -> wms_screens::BoxFuture<'a, Option<wms_library::ArtistFacts>> {
        Box::pin(async move {
            // A page doesn't wait for a slow answer: the lookup goes on and is kept for the next visit.
            const PAGE: std::time::Duration = std::time::Duration::from_millis(1500);
            let asked = self.0.shared.library.artist_facts(viewer, artist, self.0.online());
            let found = tokio::time::timeout(PAGE, asked).await.ok()?;
            found.inspect_err(|error| tracing::debug!(%error, "an artist's facts couldn't be read")).ok().flatten()
        })
    }
}

/// Where a title can be watched, asked of the metadata services through the scan's way out.
pub struct WatchOffers(pub Arc<Scan>);

impl std::fmt::Debug for WatchOffers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WatchOffers")
    }
}

impl wms_library_screens::WatchLookup for WatchOffers {
    fn offers<'a>(
        &'a self,
        target: wms_library::ListingTarget,
    ) -> wms_screens::BoxFuture<'a, Option<(String, Vec<wms_library_screens::WatchOffer>)>> {
        Box::pin(async move {
            use wms_metadata::listings::OfferKind;
            use wms_metadata::merge::TitleKind;
            let meta = self.0.sources().await.ok()?.meta;
            let kind = if target.show { TitleKind::Show } else { TitleKind::Film };
            let (tv, id, _) = meta
                .check_listing(kind, &target.title, target.year, target.provider, target.no_match, &target.region)
                .await
                .ok()?;
            if id.is_empty() {
                return None;
            }
            let all = meta.watch_offers(tv == "tv", &id, &target.region).await.ok()?;
            let offers = all
                .offers
                .into_iter()
                .map(|o| wms_library_screens::WatchOffer {
                    name: o.name,
                    logo: o.logo,
                    how: match o.kind {
                        OfferKind::Stream => "Stream",
                        OfferKind::Free => "Free",
                        OfferKind::Ads => "Ads",
                        OfferKind::Rent => "Rent",
                        OfferKind::Buy => "Buy",
                    }
                    .into(),
                })
                .collect();
            Some((all.link, offers))
        })
    }
}

#[cfg(test)]
mod tests {
    use wms_metadata::config::TitleLang;

    #[test]
    fn the_free_services_and_the_anime_titles_are_as_the_settings_say() {
        let mut config = wms_metadata::Config::default();
        let usual = (config.tvmaze_on, config.wikidata_on, config.anime_titles);
        super::switch(&mut config, &std::collections::BTreeMap::new());
        assert_eq!((config.tvmaze_on, config.wikidata_on, config.anime_titles), usual, "nobody has chosen");
        for (word, titles) in
            [("romaji", TitleLang::Romaji), ("native", TitleLang::Native), ("english", TitleLang::English)]
        {
            let kept = [("tvmaze", "0"), ("wikidata", "1"), ("animeTitles", word)];
            super::switch(&mut config, &kept.map(|(k, v)| (k.to_owned(), v.to_owned())).into());
            assert_eq!((config.tvmaze_on, config.wikidata_on, config.anime_titles), (false, true, titles));
        }
    }
}
