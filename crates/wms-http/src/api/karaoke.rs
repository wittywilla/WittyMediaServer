// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Karaoke: what a song has to sing to, making it, and its parts. The rules are `wms-karaoke`'s; here are the library's visibility rules and the contract's words.

use std::{
    path::PathBuf,
    sync::{
        Arc, PoisonError, RwLock,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
};

use axum::response::Response;
use wms_api::{Outcome, rt::Upload, server::KaraokeApi};
use wms_core::Viewer;
use wms_karaoke as kk;
use wms_library as library;

use super::*;
use crate::{App, Caller, watching::Counting};

/// What the server gives karaoke to work with.
pub struct KaraokeSetup {
    /// Where uploads and what is made are kept.
    pub extras_dir: PathBuf,
    /// Where a separator works.
    pub work_dir: PathBuf,
    /// The separator program the owner named (`stemSeparator`), if any.
    pub command: Option<String>,
    /// FFmpeg, when there is one.
    pub tools: Option<wms_media::Tools>,
    /// How small the machine is.
    pub machine: wms_config::MachineClass,
    /// Whether people are being served work a separation should wait for.
    pub busy: Arc<dyn Fn() -> bool + Send + Sync>,
}

/// Karaoke as the app holds it.
pub(crate) struct Karaoke {
    service: kk::Karaoke,
    /// The settings as last read; the service asks for them without waiting.
    settings: Arc<RwLock<kk::Settings>>,
    /// The song being made ahead of time; 0 when none is.
    making: AtomicI64,
    /// What waits has no room.
    full: AtomicBool,
}

impl std::fmt::Debug for Karaoke {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Karaoke")
    }
}

impl Karaoke {
    pub(crate) fn new(setup: KaraokeSetup) -> Karaoke {
        let settings = Arc::new(RwLock::new(kk::Settings::default()));
        let read = Arc::clone(&settings);
        let service = kk::Karaoke::new(kk::Config {
            extras_dir: setup.extras_dir,
            work_dir: setup.work_dir,
            command: setup.command,
            tools: setup.tools,
            machine: setup.machine,
            settings: Arc::new(move || read.read().unwrap_or_else(PoisonError::into_inner).clone()),
            busy: setup.busy,
        });
        Karaoke { service, settings, making: AtomicI64::new(0), full: AtomicBool::new(false) }
    }
}

fn karaoke_problem(error: kk::Error) -> Problem {
    let words = error.to_string();
    match error {
        kk::Error::TooBig => {
            Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "That file is too big").detail(words)
        }
        kk::Error::BadType => {
            Problem::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "wrong_type", "That isn't a sound file").detail(words)
        }
        kk::Error::BadName => Problem::new(StatusCode::BAD_REQUEST, "invalid", "There's no such part").detail(words),
        other => Problem::internal(&other),
    }
}

fn not_a_song() -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "not_a_song", "Only songs have karaoke and stems")
}

fn count(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// A name the crate serialises as a word.
fn word(value: impl serde::Serialize) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

fn state_out(s: kk::State) -> KaraokeState {
    KaraokeState {
        state: s.state.into(),
        quality: s.quality.into(),
        mix: s.mix.into(),
        stems: s
            .stems
            .into_iter()
            .map(|p| KaraokePart { name: p.name.into(), role: p.role.into(), mime: p.mime.into(), version: p.version })
            .collect(),
        version: s.version,
        improving: s.improving,
        progress: s.progress.map(i32::from),
        can_improve: s.can_improve,
        reason: s.reason.into(),
        message: s.message,
        poll_seconds: i32::try_from(s.poll_seconds).unwrap_or(0),
        ways: s.ways.into_iter().map(way_out).collect(),
        way: s.way.into(),
    }
}

fn stem_out(s: kk::Stem) -> Stem {
    Stem { name: s.name.into(), source: word(s.source), mime: s.mime.into(), size: count(s.size) }
}

/// The way an app asked for, when it named one.
fn picked(way: Option<&str>) -> Result<Option<kk::Pick>, Problem> {
    let unknown = || Problem::new(StatusCode::BAD_REQUEST, "invalid", "There's no such way");
    way.filter(|w| !w.is_empty()).map(|w| kk::Pick::parse(w).ok_or_else(unknown)).transpose()
}

fn way_out(w: kk::Way) -> KaraokeWay {
    KaraokeWay { id: w.id.into(), name: w.name.into(), available: w.available, reason: w.reason.into() }
}

impl App {
    /// Gives the server karaoke: the routes for it answer through this.
    #[must_use]
    pub fn karaoke(self, setup: KaraokeSetup) -> App {
        self.enable_karaoke(setup);
        self
    }

    /// The same, once, for every clone of this app: FFmpeg can be looked for after the server is answering.
    pub fn enable_karaoke(&self, setup: KaraokeSetup) {
        let _ = self.karaoke.get_or_init(|| Arc::new(Karaoke::new(setup)));
    }

    fn karaoke_held(&self) -> Result<&Arc<Karaoke>, Problem> {
        self.karaoke.get().ok_or_else(|| unavailable("This server has no karaoke."))
    }

    /// The karaoke service, with the settings as they are now.
    async fn karaoke_now(&self) -> Result<&kk::Karaoke, Problem> {
        let held = self.karaoke_held()?;
        self.read_karaoke_settings(held).await.map_err(problem)?;
        Ok(&held.service)
    }

    async fn read_karaoke_settings(&self, held: &Karaoke) -> Result<kk::Settings, core::Error> {
        let keys = ["karaokeAuto", "karaokeCacheMB"].map(str::to_owned);
        let kept = self.core.stored(keys.to_vec()).await?;
        let read = kk::Settings::read(|key| kept.get(key).cloned());
        held.settings.write().unwrap_or_else(PoisonError::into_inner).clone_from(&read);
        Ok(read)
    }

    /// Makes the next song somebody chose to have ready, when nobody plays anything. True when there may be more to do
    /// at once.
    #[doc(hidden)]
    pub async fn karaoke_ahead_step(&self) -> bool {
        let Some(held) = self.karaoke.get() else { return false };
        if self.core.playing_now() > 0 {
            return false;
        }
        let done = async {
            let Some((id, account)) = self.library.karaoke_next().await.map_err(|e| e.to_string())? else {
                held.full.store(false, Ordering::Relaxed);
                return Ok(false);
            };
            self.read_karaoke_settings(held).await.map_err(|e| e.to_string())?;
            // As they are now: neither for who may no longer hear the song, nor for who may no longer ask.
            let viewer = self.core.viewer_for(account).await.map_err(|e| e.to_string())?;
            let song = match &viewer {
                Some(v) if held.service.may_make(v.is_admin()) => self.song_on_disk(v, &id.to_string()).await.ok(),
                Some(_) => return Ok(false),
                None => None,
            };
            let made = match song {
                None => kk::Made::Failed("not-a-file"),
                Some(song) => {
                    held.making.store(id, Ordering::Relaxed);
                    let made = held.service.make_ahead(&song).await;
                    held.making.store(0, Ordering::Relaxed);
                    made.map_err(|e| e.to_string())?
                }
            };
            held.full.store(made == kk::Made::Full, Ordering::Relaxed);
            let (state, reason) = match made {
                kk::Made::Later | kk::Made::Full => return Ok(false),
                kk::Made::Ready => (library::Ahead::Ready, ""),
                kk::Made::Failed(reason) => (library::Ahead::Failed, reason),
            };
            self.library.karaoke_note(id, state, reason).await.map_err(|e| e.to_string())?;
            Ok::<_, String>(true)
        };
        done.await.unwrap_or_else(|error| {
            tracing::warn!(cat = "extras", %error, "a song couldn't be made ready to sing to");
            false
        })
    }

    async fn karaoke_ahead_of(&self, viewer: &Viewer) -> Result<KaraokeAhead, Problem> {
        let service = self.karaoke_now().await?;
        let held = self.karaoke_held()?;
        let chosen = self.library.karaoke_chosen(viewer).await.map_err(library_problem)?;
        let making = held.making.load(Ordering::Relaxed);
        let ids = chosen.iter().filter(|c| c.state == library::Ahead::Ready || c.song.id == making);
        let paths = self.library.song_paths(ids.map(|c| c.song.id).collect()).await.map_err(library_problem)?;
        let files: Vec<kk::Song> = paths.into_iter().map(|(id, path)| kk::Song { id, path }).collect();
        let progress = files.iter().find(|s| s.id == making).and_then(|s| service.progress(s));
        let there = service.have(files).await.map_err(karaoke_problem)?;
        let mut all = KaraokeAhead {
            songs: Vec::with_capacity(chosen.len()),
            waiting: 0,
            ready: 0,
            failed: 0,
            most: i32::try_from(library::MAX_AHEAD).unwrap_or(i32::MAX),
            full: held.full.load(Ordering::Relaxed),
            may_choose: service.may_make(viewer.is_admin()),
        };
        for c in chosen {
            let id = c.song.id;
            let state = match c.state {
                library::Ahead::Waiting if id == making => "making",
                library::Ahead::Ready if !there.contains(&id) => "cleared",
                other => other.word(),
            };
            match state {
                "waiting" | "making" => all.waiting += 1,
                "ready" => all.ready += 1,
                "failed" => all.failed += 1,
                _ => {}
            }
            all.songs.push(KaraokeAheadSong {
                song: super::music_browse::song(c.song),
                state: state.into(),
                progress: progress.filter(|_| state == "making").map(i32::from),
                message: if state == "failed" { kk::Karaoke::why(&c.reason).into() } else { String::new() },
            });
        }
        Ok(all)
    }

    /// Clears what was made for songs that are gone. Uploads stay, and a song whose file is only missing is still a
    /// song.
    #[doc(hidden)]
    pub async fn karaoke_sweep(&self) {
        let Some(held) = self.karaoke.get() else { return };
        let swept = async {
            let listed = held.service.folder_songs().await.map_err(|e| e.to_string())?;
            let ids = listed.iter().copied().collect();
            let songs = self.library.song_paths(ids).await.map_err(|e| e.to_string())?;
            held.service.sweep(listed, songs).await.map_err(|e| e.to_string())
        };
        if let Err(error) = swept.await {
            tracing::warn!(cat = "extras", %error, "the folders of deleted songs couldn't be cleared");
        }
    }

    /// Removes what was kept for a title a person has forgotten, uploads too. `songs` are its paths, read before it
    /// was forgotten.
    pub(super) async fn karaoke_forget(&self, songs: Vec<(i64, PathBuf)>) {
        let Some(held) = self.karaoke.get() else { return };
        if let Err(error) = held.service.forget(songs).await {
            tracing::warn!(cat = "extras", %error, "a forgotten song's karaoke couldn't be removed");
        }
    }

    /// Finds uploads made for this song before it was added again or moved.
    async fn adopt_uploads(&self, service: &kk::Karaoke, song: &kk::Song) -> Result<(), Problem> {
        let like = service.like(song).await.map_err(karaoke_problem)?;
        if like.is_empty() {
            return Ok(());
        }
        let songs = self.library.song_paths(like.into_iter().collect()).await.map_err(library_problem)?;
        service.adopt(song, songs).await.map_err(karaoke_problem)
    }

    /// The server is stopping: what is waiting to be made is given up.
    pub async fn stop_karaoke(&self) {
        if let Some(held) = self.karaoke.get() {
            held.service.shutdown();
        }
    }

    /// A song's vocals on their own, when it already has them: uploaded, beside it, or made by a separator. Nothing
    /// is separated for this.
    pub(super) async fn separated_voice(&self, id: i64, path: PathBuf) -> Option<PathBuf> {
        let service = &self.karaoke.get()?.service;
        let stems = service.stems(&kk::Song { id, path }).await.ok()?;
        stems.into_iter().find(|s| s.name == "vocals" && s.source != kk::stems::Source::Approximate).map(|s| s.path)
    }

    /// The song a viewer may see, and its file when it has one here.
    async fn karaoke_song(&self, viewer: &Viewer, item_id: &str) -> Result<(i64, Option<PathBuf>), Problem> {
        let id = number(item_id)?;
        let item = self.library.item(viewer, id).await.map_err(library_problem)?;
        if item.kind != wms_library::ItemKind::Track {
            return Err(not_a_song());
        }
        let files = self.library.media_files(viewer, id).await.map_err(library_problem)?;
        Ok((id, files.first().map(|f| PathBuf::from(&f.path)).filter(|p| p.is_absolute())))
    }

    /// The same for what needs the file.
    async fn song_on_disk(&self, viewer: &Viewer, item_id: &str) -> Result<kk::Song, Problem> {
        let (id, path) = self.karaoke_song(viewer, item_id).await?;
        let path = path.ok_or_else(Problem::not_found)?;
        Ok(kk::Song { id, path })
    }

    async fn karaoke_state(
        &self,
        caller: &Caller,
        item_id: &str,
        prepare: Option<bool>,
        way: Option<&str>,
    ) -> Result<KaraokeState, Problem> {
        let pick = picked(way)?;
        let viewer = caller.viewer()?;
        let (id, path) = self.karaoke_song(viewer, item_id).await?;
        let service = self.karaoke_now().await?;
        let Some(path) = path else {
            return Ok(state_out(kk::State {
                reason: "not-a-file",
                message: "Only a song that is a file in a library has karaoke.".into(),
                ..kk::State::default()
            }));
        };
        let ask = kk::Ask { account: viewer.account.id, admin: viewer.is_admin() };
        let song = kk::Song { id, path };
        self.adopt_uploads(service, &song).await?;
        Ok(state_out(service.state_of(&song, ask, prepare, pick).await.map_err(karaoke_problem)?))
    }
}

impl KaraokeApi for App {
    async fn get_karaoke(&self, caller: Caller, item_id: String, query: GetKaraokeQuery) -> Outcome<KaraokeState> {
        Ok(self.karaoke_state(&caller, &item_id, None, query.way.as_deref()).await?.into())
    }

    async fn prepare_karaoke(&self, caller: Caller, item_id: String, body: KaraokePrepare) -> Outcome<KaraokeState> {
        let quick = Some(body.quick.unwrap_or(true));
        Ok(self.karaoke_state(&caller, &item_id, quick, body.way.as_deref()).await?.into())
    }

    async fn list_stems(&self, caller: Caller, item_id: String) -> Outcome<StemList> {
        let (id, path) = self.karaoke_song(caller.viewer()?, &item_id).await?;
        let stems = match path {
            Some(path) => {
                let service = self.karaoke_now().await?;
                let song = kk::Song { id, path };
                self.adopt_uploads(service, &song).await?;
                service.stems(&song).await.map_err(karaoke_problem)?
            }
            None => Vec::new(),
        };
        let names = wms_scan::music::extras::STEM_NAMES.iter().map(|n| (*n).to_owned()).collect();
        Ok(StemList { stems: stems.into_iter().map(stem_out).collect(), names }.into())
    }

    async fn play_stem(
        &self,
        caller: Caller,
        item_id: String,
        stem: String,
        query: PlayStemQuery,
    ) -> Outcome<Response> {
        let pick = picked(query.way.as_deref())?;
        let viewer = caller.viewer()?;
        let song = self.song_on_disk(viewer, &item_id).await?;
        let service = self.karaoke_now().await?;
        self.adopt_uploads(service, &song).await?;
        let found =
            service.stem_file_of(&song, &stem, pick).await.map_err(karaoke_problem)?.ok_or_else(Problem::not_found)?;
        // Counted, and refused when the account's time is up.
        let playing = self.core.start_playing(viewer).await.map_err(problem)?;
        // Every stem of a song heard together is one stream in the statistics, and the same one as the song itself.
        let (stream, new) = self.playbacks.watching.title(viewer.account.id, song.id, &song.path);
        if new {
            let runtime = self.library.item(viewer, song.id).await.map_err(library_problem)?.runtime_ms;
            stream.show(self.stream_facts(&caller, viewer, song.id, runtime).await);
        }
        let counting = Some(Counting::new(&stream));
        let hold = ranged::Hold { login: Some((self.core.clone(), viewer.session)), cut: None, touch: None, counting };
        // The whole of a MIDI song is heard as the WAV file made of it.
        let (path, mime) = if wms_midi::is_midi_name(&found.path) {
            (self.midi_wav(&found.path).await?, "audio/wav")
        } else {
            (found.path, found.mime)
        };
        let may_see = viewer.limits.can(wms_core::Feature::SeePlaces);
        let (path, mime, written) = self.plays_for(may_see, path, mime).await?;
        Ok(ranged::serve_written(&path, mime, caller.range(), Some(playing), Some(hold), written).await?.into())
    }

    async fn upload_stem(&self, caller: Caller, item_id: String, stem: String, mut body: Upload) -> Outcome<Stem> {
        let song = self.song_on_disk(caller.viewer()?, &item_id).await?;
        let service = self.karaoke_now().await?;
        self.adopt_uploads(service, &song).await?;
        let mut upload = service.upload(&song, &stem).await.map_err(karaoke_problem)?;
        while let Some(piece) = body.chunk().await? {
            upload.write(&piece).await.map_err(karaoke_problem)?;
        }
        let kept = upload.finish().await.map_err(karaoke_problem)?;
        tracing::info!(cat = "extras", item = song.id, part = kept.name, "a stem was uploaded");
        Ok(stem_out(kept).into())
    }

    async fn delete_stem(&self, caller: Caller, item_id: String, stem: String) -> Outcome<()> {
        let song = self.song_on_disk(caller.viewer()?, &item_id).await?;
        let service = self.karaoke_now().await?;
        self.adopt_uploads(service, &song).await?;
        if !service.delete_upload(&song, &stem).await.map_err(karaoke_problem)? {
            return Err(Problem::not_found());
        }
        Ok(().into())
    }

    async fn get_karaoke_ahead(&self, caller: Caller) -> Outcome<KaraokeAhead> {
        Ok(self.karaoke_ahead_of(caller.viewer()?).await?.into())
    }

    async fn choose_karaoke_ahead(&self, caller: Caller, body: KaraokeChoice) -> Outcome<KaraokeAhead> {
        let viewer = caller.viewer()?;
        if !self.karaoke_now().await?.may_make(viewer.is_admin()) {
            let words = "This server doesn't let you have karaoke versions made. Ask an administrator.";
            return Err(Problem::new(StatusCode::FORBIDDEN, "not_allowed", "You can't have these made").detail(words));
        }
        let ids = body.item_ids.iter().map(|i| number(i)).collect::<Result<Vec<_>, _>>()?;
        self.library.karaoke_choose(viewer, ids).await.map_err(library_problem)?;
        Ok(self.karaoke_ahead_of(viewer).await?.into())
    }

    async fn clear_karaoke_ahead(&self, caller: Caller) -> Outcome<()> {
        self.library.karaoke_unchoose(caller.viewer()?.account.id, None).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn remove_karaoke_ahead(&self, caller: Caller, item_id: String) -> Outcome<()> {
        let id = Some(number(&item_id)?);
        self.library.karaoke_unchoose(caller.viewer()?.account.id, id).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn get_karaoke_status(&self, _: Caller) -> Outcome<KaraokeStatus> {
        let service = self.karaoke_now().await?;
        let s = service.status().await.map_err(karaoke_problem)?;
        Ok(KaraokeStatus {
            approximate: s.approximate,
            machine: s.machine.into(),
            auto: word(s.auto),
            cache_mb: count(s.cache_mb),
            used_bytes: count(s.used_bytes),
            songs: i32::try_from(s.songs).unwrap_or(i32::MAX),
            ways: s.ways.into_iter().map(way_out).collect(),
        }
        .into())
    }
}
