// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Karaoke: what a song has to sing to and making it, its parts, the separator the server can install, and the
//! whole-library work. The rules are `wms-karaoke`'s; here are the library's visibility rules and the contract's words.

use std::{
    path::PathBuf,
    sync::{Arc, PoisonError, RwLock},
    time::Duration,
};

use axum::response::Response;
use tokio::sync::Notify;
use wms_api::{Outcome, rt::Upload, server::KaraokeApi};
use wms_core::{TaskSpec, Unfinished, Viewer};
use wms_karaoke as kk;

use super::*;
use crate::{App, Caller, watching::Counting};

/// What the server gives karaoke to work with.
pub struct KaraokeSetup {
    /// The data folder; Demucs is installed in `separator/` inside it.
    pub data_dir: PathBuf,
    /// Where uploads and what is made are kept.
    pub extras_dir: PathBuf,
    /// Where a separator works.
    pub work_dir: PathBuf,
    /// The separator command the owner named (`stemSeparator`), if any.
    pub command: Option<String>,
    /// FFmpeg, when there is one.
    pub tools: Option<wms_media::Tools>,
    /// How small the machine is.
    pub machine: wms_config::MachineClass,
    /// Its memory in megabytes; 0 when not known.
    pub memory_mb: u64,
    /// Whether people are being served work a separation should wait for.
    pub busy: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Where to look for a separator.
    pub search: kk::Search,
    /// Where the install's files come from.
    pub downloader: Arc<dyn kk::download::Downloader>,
}

/// Karaoke as the app holds it.
pub(crate) struct Karaoke {
    service: kk::Karaoke,
    /// The settings as last read; the service asks for them without waiting.
    settings: Arc<RwLock<kk::Settings>>,
    /// Told when the settings changed.
    changed: Notify,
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
            data_dir: setup.data_dir,
            extras_dir: setup.extras_dir,
            work_dir: setup.work_dir,
            command: setup.command,
            tools: setup.tools,
            machine: setup.machine,
            memory_mb: setup.memory_mb,
            settings: Arc::new(move || read.read().unwrap_or_else(PoisonError::into_inner).clone()),
            busy: setup.busy,
            search: setup.search,
            downloader: setup.downloader,
        });
        Karaoke { service, settings, changed: Notify::new() }
    }
}

/// How often the whole-library work looks for something to do.
const LIBRARY_EVERY: Duration = Duration::from_secs(60);
/// How many songs it looks at at a time.
const PAGE: u32 = 500;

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
        separator: s.separator.into(),
        separator_note: s.separator_note,
        reason: s.reason.into(),
        message: s.message,
        poll_seconds: i32::try_from(s.poll_seconds).unwrap_or(0),
    }
}

fn stem_out(s: kk::Stem) -> Stem {
    Stem { name: s.name.into(), source: word(s.source), mime: s.mime.into(), size: count(s.size) }
}

fn separator_out(s: kk::SeparatorState) -> KaraokeSeparator {
    KaraokeSeparator {
        supported: s.supported,
        why: s.why,
        machine: s.machine.into(),
        install: KaraokeInstallProgress {
            running: s.install.running,
            phase: s.install.phase,
            percent: i32::from(s.install.percent),
            failed: s.install.failed,
        },
        demucs: s.demucs.into(),
        model: s.model.into(),
        uv: s.uv.into(),
        python: s.python.into(),
        accel: s.accel.id().into(),
        why_processor: s.why_processor,
        choices: s
            .choices
            .into_iter()
            .map(|c| KaraokeChoice {
                accel: c.accel.id().into(),
                name: c.name.into(),
                download_mb: i32::try_from(c.download_mb).unwrap_or(i32::MAX),
            })
            .collect(),
        installed: s.installed.map(|i| KaraokeInstalled {
            version: i.version,
            model: i.model,
            installed_at: count(i.installed),
            size_bytes: count(i.size_bytes),
            accel: i.accel.id().into(),
            auto: i.auto.id().into(),
            choices: i.choices.into_iter().map(|a| a.id().to_owned()).collect(),
        }),
    }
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

    /// What was installed here for karaoke; nothing when the server has no karaoke.
    pub(super) async fn karaoke_packages(&self) -> Result<Vec<kk::packages::Package>, Problem> {
        match self.karaoke.get() {
            Some(held) => held.service.packages().await.map_err(karaoke_problem),
            None => Ok(Vec::new()),
        }
    }

    /// The karaoke service, with the settings as they are now.
    async fn karaoke_now(&self) -> Result<&kk::Karaoke, Problem> {
        let held = self.karaoke_held()?;
        self.read_karaoke_settings(held).await.map_err(problem)?;
        Ok(&held.service)
    }

    async fn read_karaoke_settings(&self, held: &Karaoke) -> Result<kk::Settings, core::Error> {
        let keys = ["karaokeAuto", "karaokeCacheMB", "karaokeLibrary", "karaokeDevice"].map(str::to_owned);
        let kept = self.core.stored(keys.to_vec()).await?;
        let read = kk::Settings::read(|key| kept.get(key).cloned());
        held.settings.write().unwrap_or_else(PoisonError::into_inner).clone_from(&read);
        Ok(read)
    }

    /// The settings changed: the whole-library work looks again.
    pub(super) fn karaoke_settings_changed(&self) {
        if let Some(held) = self.karaoke.get() {
            held.changed.notify_one();
        }
    }

    /// The whole-library work (`karaokeLibrary`): one song at a time while the server is idle. It sleeps until the
    /// setting is on. It never ends: run it on a task of its own and abort that. Nothing happens without karaoke.
    pub async fn karaoke_work(&self) {
        let Some(held) = self.karaoke.get().cloned() else { return };
        self.karaoke_sweep().await;
        loop {
            let settings = self.read_karaoke_settings(&held).await.unwrap_or_default();
            if !settings.library_when_idle {
                held.changed.notified().await;
                continue;
            }
            if self.karaoke_library_step().await.is_err() {
                tracing::warn!(cat = "extras", "the library's karaoke work couldn't go on");
            }
            tokio::select! {
                () = tokio::time::sleep(LIBRARY_EVERY) => {}
                () = held.changed.notified() => {}
            }
        }
    }

    /// Queues at most one song of the library that has no real parts yet.
    #[doc(hidden)]
    pub async fn karaoke_library_step(&self) -> Result<(), Problem> {
        let held = self.karaoke_held()?;
        self.read_karaoke_settings(held).await.map_err(problem)?;
        let mut after = 0;
        loop {
            let page = self.library.song_files(after, PAGE).await.map_err(library_problem)?;
            let Some(last) = page.last() else { return Ok(()) };
            after = last.0;
            let songs: Vec<_> = page.into_iter().map(|(id, path)| kk::Song { id, path: path.into() }).collect();
            // A song added again first takes back its uploads, or it would be separated for nothing.
            for song in held.service.waiting(&songs).await.map_err(karaoke_problem)? {
                self.adopt_uploads(&held.service, &song).await?;
            }
            match held.service.library_step(songs).await.map_err(karaoke_problem)? {
                kk::service::LibraryStep::Waiting("every song is done") => {}
                _ => return Ok(()),
            }
        }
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

    /// The server is stopping: what is being made is given up and the separator is stopped.
    pub async fn stop_karaoke(&self) {
        if let Some(held) = self.karaoke.get() {
            held.service.shutdown().await;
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
    ) -> Result<KaraokeState, Problem> {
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
        Ok(state_out(service.state(&song, ask, prepare).await.map_err(karaoke_problem)?))
    }

    async fn separator_now(&self) -> Result<KaraokeSeparator, Problem> {
        Ok(separator_out(self.karaoke_now().await?.separator_state().await.map_err(karaoke_problem)?))
    }

    /// Shows a running install among the server's tasks, and stops it when the task is cancelled.
    async fn follow_install(&self, service: kk::Karaoke, by: i64) {
        let spec = TaskSpec { by: Some(by), ..TaskSpec::new("separator-install", "Installing Demucs for karaoke") };
        let started = self
            .core
            .start_task(spec, move |progress| async move {
                loop {
                    let state = service.separator_state().await.map_err(|e| Unfinished::Failed(e.to_string()))?;
                    if !state.install.running {
                        return match state.install.failed.is_empty() {
                            true if state.installed.is_some() => Ok("Demucs is installed.".into()),
                            true => Err(Unfinished::Cancelled),
                            false => Err(Unfinished::Failed(state.install.failed)),
                        };
                    }
                    progress.report(Some(state.install.percent), state.install.phase);
                    if progress.check().is_err() {
                        service.remove_separator().await.map_err(|e| Unfinished::Failed(e.to_string()))?;
                        return Err(Unfinished::Cancelled);
                    }
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
            })
            .await;
        if let Err(error) = started {
            tracing::debug!(cat = "extras", %error, "the install is already among the tasks");
        }
    }
}

impl KaraokeApi for App {
    async fn get_karaoke(&self, caller: Caller, item_id: String) -> Outcome<KaraokeState> {
        Ok(self.karaoke_state(&caller, &item_id, None).await?.into())
    }

    async fn prepare_karaoke(&self, caller: Caller, item_id: String, body: KaraokePrepare) -> Outcome<KaraokeState> {
        Ok(self.karaoke_state(&caller, &item_id, Some(body.quick.unwrap_or(true))).await?.into())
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

    async fn play_stem(&self, caller: Caller, item_id: String, stem: String) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let song = self.song_on_disk(viewer, &item_id).await?;
        let service = self.karaoke_now().await?;
        self.adopt_uploads(service, &song).await?;
        let found = service.stem_file(&song, &stem).await.map_err(karaoke_problem)?.ok_or_else(Problem::not_found)?;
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
        Ok(ranged::serve(&path, mime, caller.range(), Some(playing), Some(hold)).await?.into())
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

    async fn get_karaoke_separator(&self, _: Caller) -> Outcome<KaraokeSeparator> {
        Ok(self.separator_now().await?.into())
    }

    async fn install_karaoke_separator(&self, caller: Caller, body: KaraokeInstall) -> Outcome<KaraokeSeparator> {
        let by = caller.viewer()?.account.id;
        let service = self.karaoke_now().await?.clone();
        let accel = body.accel.and_then(|a| kk::Accel::parse(&word(a)));
        match service.install(accel) {
            kk::InstallAnswer::Refused(reason, why) => {
                let code = reason.replace('-', "_");
                return Err(Problem::new(StatusCode::CONFLICT, &code, "Demucs can't be installed").detail(why));
            }
            kk::InstallAnswer::Started => {
                tracing::info!(cat = "extras", by, "an install of Demucs was asked for");
                self.follow_install(service, by).await;
            }
            kk::InstallAnswer::Running => {}
        }
        Ok(self.separator_now().await?.into())
    }

    async fn remove_karaoke_separator(&self, caller: Caller) -> Outcome<KaraokeSeparator> {
        let by = caller.viewer()?.account.id;
        let service = self.karaoke_now().await?;
        service.remove_separator().await.map_err(karaoke_problem)?;
        tracing::info!(cat = "extras", by, "the installed separator was removed");
        Ok(self.separator_now().await?.into())
    }

    async fn get_karaoke_status(&self, _: Caller, query: GetKaraokeStatusQuery) -> Outcome<KaraokeStatus> {
        let service = self.karaoke_now().await?;
        let s = service.status(query.look.unwrap_or(false)).await.map_err(karaoke_problem)?;
        Ok(KaraokeStatus {
            separator: KaraokeFound {
                available: s.separator.available,
                name: s.separator.name,
                version: s.separator.version,
                source: s.separator.source.map(word).unwrap_or_default(),
                usable: s.separator.usable,
            },
            approximate: s.approximate,
            machine: s.machine.into(),
            auto: word(s.auto),
            cache_mb: count(s.cache_mb),
            used_bytes: count(s.used_bytes),
            songs: i32::try_from(s.songs).unwrap_or(i32::MAX),
        }
        .into())
    }
}
