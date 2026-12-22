// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looking for, downloading and installing new releases of the server.
//!
//! Nothing is installed unless the release's checksum list carries a valid Ed25519 signature from a key built into
//! this program, and the downloaded package matches its checksum. Installing replaces the program's files next to the
//! running ones and never touches the data folder.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use ed25519_dalek::VerifyingKey;
use serde::Serialize;
use tokio::io::AsyncWriteExt;

use crate::{
    Error,
    apply::{cleanup, record_old, swap},
    extract::extract,
    fetch::{Fetcher, PAGE},
    installer::{Installer, installer_for},
    layout::{self, Kind, Package},
    paths::{STAGE_DIR, file_exists, real_path, within},
    release::{GhRelease, Platform, RELEASES_PAGE, REPO, Release, has_own, latest},
    verify::{parse_sums, trusted_keys, verify_sums},
    version::{Channel, channel_of, valid},
    withdrawn::{self, Withdrawals},
};

/// The exit code with which the server asks the program that started it (the tray app, the service manager) to start
/// it again after an update.
pub const EXIT_RESTART: i32 = 75;

const MAX_SUMS_BYTES: u64 = 256 << 10;
const MAX_SIG_BYTES: u64 = 4 << 10;
/// The largest package: the biggest is a few hundred MB.
pub(crate) const MAX_ARCHIVE: u64 = 1 << 30;

/// Where an update stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// Nothing is being installed.
    Idle,
    /// The package is coming.
    Downloading,
    /// Its signature and checksum are being checked.
    Verifying,
    /// Files are being replaced.
    Installing,
    /// The new files are in place and the server is about to start them.
    Restarting,
    /// The last install didn't work.
    Failed,
}

impl Phase {
    /// Whether an install is going on.
    pub fn working(self) -> bool {
        !matches!(self, Phase::Idle | Phase::Failed)
    }
}

/// How an administrator updates this copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    /// The server replaces its own files and restarts.
    Apply,
    /// Download the installer, then run it.
    Installer,
    /// Pull the new image and recreate the container.
    Docker,
}

/// The newest release for this system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Info {
    /// The version.
    pub version: String,
    /// Its title.
    pub title: String,
    /// Its notes, in Markdown.
    pub notes: String,
    /// What changed in each version after the running one, newest first.
    pub changes: Vec<crate::Change>,
    /// Its page.
    pub url: String,
    /// When it came out (milliseconds since 1970), when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published: Option<i64>,
    /// A pre-release.
    pub prerelease: bool,
    /// It carries a signed checksum list.
    pub signed: bool,
    /// The package's size in bytes.
    pub size: u64,
}

/// What Settings shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// The running version.
    pub current: String,
    /// The channel new versions come from.
    pub channel: Channel,
    /// An administrator chose that channel. Until then it's the running version's own.
    pub channel_chosen: bool,
    /// The newest release, only when newer than the running one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest: Option<Info>,
    /// Why the running version was taken back, by the project's signed list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub withdrawn: Option<String>,
    /// When the last check ended (milliseconds since 1970).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<i64>,
    /// Why the last check failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_error: Option<String>,
    /// Where an install stands.
    pub phase: Phase,
    /// Bytes downloaded.
    pub done: u64,
    /// Bytes to download.
    pub total: u64,
    /// Why the last install failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// This copy can replace its own files.
    pub can_apply: bool,
    /// Why this copy can't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The releases page.
    pub page: String,
    /// How an administrator updates this copy, when only the release page can't help.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<Method>,
    /// The installer, with [`Method::Installer`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installer: Option<Installer>,
    /// The image to pull, with [`Method::Docker`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

/// A step of an update, for the activity panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// What it is doing, in a few words.
    pub words: &'static str,
    /// Bytes done.
    pub done: u64,
    /// Bytes to do.
    pub total: u64,
}

pub(crate) struct State {
    /// The channel an administrator chose.
    follows: Option<Channel>,
    pub(crate) rel: Option<Release>,
    pub(crate) status: Status,
    pub(crate) checked: Option<Instant>,
    pub(crate) held_until: Option<SystemTime>,
    pub(crate) busy: bool,
    reason: Option<(Instant, String)>,
    pub(crate) withdrawn: Option<Withdrawals>,
    pub(crate) withdrawn_file: Option<PathBuf>,
    pub(crate) dl: Installer,
    pub(crate) dl_busy: bool,
}

pub(crate) struct Inner {
    pub(crate) current: String,
    pub(crate) dir: PathBuf,
    pub(crate) protect: Vec<PathBuf>,
    pub(crate) fetcher: Fetcher,
    pub(crate) keys: Vec<VerifyingKey>,
    pub(crate) platform: Platform,
    pub(crate) container: bool,
    pub(crate) restart: Option<Arc<dyn Fn() + Send + Sync>>,
    pub(crate) reporter: Option<Arc<dyn Fn(Progress) + Send + Sync>>,
    pub(crate) download_dir: Option<PathBuf>,
    pub(crate) restart_delay: Duration,
    pub(crate) repo: String,
    pub(crate) state: Mutex<State>,
    check_lock: tokio::sync::Mutex<()>,
}

/// Checks for, downloads and installs releases. Cloning shares everything.
#[derive(Clone)]
pub struct Updater(pub(crate) Arc<Inner>);

impl std::fmt::Debug for Updater {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Updater").field("current", &self.0.current).finish_non_exhaustive()
    }
}

/// Whether this program runs in a container: Docker, or the image's own marker.
pub fn in_container() -> bool {
    Path::new("/.dockerenv").exists() || std::env::var("WITTY_DOCKER").is_ok_and(|v| v == "1")
}

impl Updater {
    /// Prepares an updater for the program in `dir`, running version `current`. `protect` are folders and files that
    /// are never written (data, cache, config).
    pub fn new(current: &str, dir: &Path, protect: &[PathBuf], fetcher: Fetcher) -> Updater {
        let status = Status {
            current: current.to_owned(),
            channel: channel_of(current),
            channel_chosen: false,
            latest: None,
            withdrawn: None,
            checked_at: None,
            check_error: None,
            phase: Phase::Idle,
            done: 0,
            total: 0,
            error: None,
            can_apply: false,
            reason: None,
            page: RELEASES_PAGE.to_owned(),
            method: None,
            installer: None,
            image: None,
        };
        let inner = Inner {
            current: current.to_owned(),
            dir: real_path(dir),
            protect: protect.iter().filter(|p| !p.as_os_str().is_empty()).map(|p| real_path(p)).collect(),
            fetcher,
            keys: trusted_keys(),
            platform: Platform::current(),
            container: in_container(),
            restart: None,
            reporter: None,
            download_dir: None,
            restart_delay: Duration::from_millis(1500),
            repo: REPO.to_owned(),
            state: Mutex::new(State {
                follows: None,
                rel: None,
                status,
                checked: None,
                held_until: None,
                busy: false,
                reason: None,
                withdrawn: None,
                withdrawn_file: None,
                dl: Installer::default(),
                dl_busy: false,
            }),
            check_lock: tokio::sync::Mutex::new(()),
        };
        Updater(Arc::new(inner))
    }

    fn edit(mut self, change: impl FnOnce(&mut Inner)) -> Updater {
        // Builders run before the updater is shared.
        if let Some(inner) = Arc::get_mut(&mut self.0) {
            change(inner);
        }
        self
    }

    /// Called once the new files are in place: it should stop the server and start the new version (exit code
    /// [`EXIT_RESTART`]). Without it, this copy can't update itself.
    pub fn with_restart(self, restart: impl Fn() + Send + Sync + 'static) -> Updater {
        self.edit(|i| i.restart = Some(Arc::new(restart)))
    }

    /// Told every step of an install or an installer download, for the activity panel.
    pub fn with_reporter(self, reporter: impl Fn(Progress) + Send + Sync + 'static) -> Updater {
        self.edit(|i| i.reporter = Some(Arc::new(reporter)))
    }

    /// Where an installer is kept for the admin to run. Without it, none is offered.
    pub fn with_download_dir(self, dir: &Path) -> Updater {
        let dir = dir.to_path_buf();
        self.edit(|i| i.download_dir = Some(dir))
    }

    /// The system this copy runs on, when not the one the program was built for.
    pub fn with_platform(self, platform: Platform) -> Updater {
        self.edit(|i| i.platform = platform)
    }

    /// Whether this copy runs in a container.
    pub fn with_container(self, container: bool) -> Updater {
        self.edit(|i| i.container = container)
    }

    /// How long the server waits after an install before it restarts, so Settings can show "restarting".
    pub fn with_restart_delay(self, delay: Duration) -> Updater {
        self.edit(|i| i.restart_delay = delay)
    }

    /// Trusts one more signing key. Tests and development builds only: release builds trust the built-in keys alone.
    #[cfg(any(test, feature = "dev-feed"))]
    pub fn with_extra_key(self, key: VerifyingKey) -> Updater {
        self.edit(|i| i.keys.push(key))
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn report(&self, words: &'static str, done: u64, total: u64) {
        if let Some(r) = &self.0.reporter {
            r(Progress { words, done, total });
        }
    }

    /// Reads the withdrawn-versions list kept from earlier checks, and keeps later ones in `file`. Without a place to
    /// keep it, a list is only remembered until the server next starts.
    pub fn load_withdrawals(&self, file: &Path) {
        let mut s = self.lock();
        s.withdrawn_file = Some(file.to_path_buf());
        s.withdrawn = withdrawn::load(file);
    }

    /// Removes what an earlier update left: files it set aside, and downloads that are no longer newer. Run at start.
    pub fn clean_up(&self) {
        cleanup(&self.0.dir);
        self.clean_downloads();
    }

    /// The package this copy is.
    pub fn kind(&self) -> Kind {
        Package::find(&self.0.dir.join(layout::exe(layout::DESKTOP_APP))).kind
    }

    /// The last known state.
    pub fn status(&self) -> Status {
        let mut s = self.lock();
        let mut st = s.status.clone();
        st.withdrawn = s.withdrawn.as_ref().and_then(|w| w.reason(&self.0.current));
        st.can_apply = false;
        st.reason = None;
        st.method = None;
        st.installer = None;
        st.image = None;
        if let Some(latest) = st.latest.clone() {
            let fresh = s.reason.as_ref().is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(30));
            if !fresh {
                let why = self.cannot_apply();
                s.reason = Some((Instant::now(), why));
            }
            let why = s.reason.as_ref().map(|(_, w)| w.clone()).unwrap_or_default();
            let kind = self.kind();
            if self.0.container {
                st.reason = Some(why);
                st.method = Some(Method::Docker);
                st.image = Some(self.docker_image(st.channel));
            } else if !latest.signed {
                st.reason = Some(
                    "This release is not signed, so it can't be installed from here. Download it from GitHub.".into(),
                );
            } else if why.is_empty() {
                st.can_apply = true;
                st.method = Some(Method::Apply);
            } else {
                st.reason = Some(why);
                if let Some(asset) = installer_for(&self.0, s.rel.as_ref(), kind) {
                    let mut installer =
                        Installer { name: asset.name.clone(), size: asset.size, ..Installer::default() };
                    if s.dl.name == asset.name {
                        installer = s.dl.clone();
                    }
                    st.method = Some(Method::Installer);
                    st.installer = Some(installer);
                }
            }
        }
        st
    }

    /// The channel new versions come from: the one chosen, or the running version's own.
    pub fn channel(&self) -> Channel {
        self.lock().follows.unwrap_or_else(|| channel_of(&self.0.current))
    }

    /// Follows another channel from now on, or without one the running version's own. What an earlier check found on
    /// the channel before is forgotten, and the next check asks again. An install that has started goes on.
    pub fn follow(&self, channel: Option<Channel>) {
        let mut s = self.lock();
        let own = channel_of(&self.0.current);
        let (was, now) = (s.follows.unwrap_or(own), channel.unwrap_or(own));
        s.follows = channel;
        s.status.channel = now;
        s.status.channel_chosen = channel.is_some();
        if was != now {
            s.rel = None;
            s.status.latest = None;
            s.status.check_error = None;
            s.checked = None;
        }
    }

    /// The newer version found by the last check.
    pub fn available(&self) -> Option<String> {
        self.lock().status.latest.as_ref().map(|l| l.version.clone())
    }

    /// Asks GitHub for releases unless the last answer is younger than `max_age`. Concurrent calls share one request.
    /// A rate-limited answer is respected until the time GitHub gave: nothing is asked before then.
    pub async fn check(&self, max_age: Duration) -> Status {
        let _turn = self.0.check_lock.lock().await;
        {
            let mut s = self.lock();
            if s.checked.is_some_and(|at| at.elapsed() < max_age) {
                drop(s);
                return self.status();
            }
            if let Some(until) = s.held_until {
                if SystemTime::now() < until {
                    s.status.check_error = Some(crate::error::RateLimited { until }.to_string());
                    drop(s);
                    return self.status();
                }
                s.held_until = None;
            }
        }
        let follows = self.channel();
        let outcome = tokio::time::timeout(Duration::from_secs(45), self.look(follows)).await;
        let outcome = outcome.unwrap_or_else(|_| Err(Error::say("GitHub didn't answer in time.")));
        let now_follows = self.channel();
        let mut s = self.lock();
        // Another channel was chosen meanwhile: this answer is about the one before, and the next check asks again.
        if follows != now_follows {
            if let Err(Error::RateLimited(limit)) = &outcome {
                s.held_until = Some(limit.until);
            }
            drop(s);
            return self.status();
        }
        s.checked = Some(Instant::now());
        s.status.checked_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()
            .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        match outcome {
            Err(e) => {
                if let Error::RateLimited(limit) = &e {
                    s.held_until = Some(limit.until);
                }
                s.status.check_error = Some(e.to_string());
                tracing::warn!(cat = "update", error = %e, "the update check failed");
            }
            Ok(rel) => {
                s.status.check_error = None;
                s.status.latest = rel.as_ref().map(|r| Info {
                    version: r.version.clone(),
                    title: r.title.clone(),
                    notes: r.notes.clone(),
                    changes: r.changes.clone(),
                    url: r.page.clone(),
                    published: (r.published_ms != 0).then_some(r.published_ms),
                    prerelease: r.prerelease,
                    signed: r.signed(),
                    size: r.archive.size,
                });
                if let Some(r) = &rel {
                    tracing::info!(cat = "update", version = %r.version, current = %self.0.current, "an update is available");
                }
                s.rel = rel;
            }
        }
        drop(s);
        self.status()
    }

    async fn look(&self, follows: Channel) -> Result<Option<Release>, Error> {
        let own = |found: &[GhRelease]| has_own(found, follows);
        let mut releases = self.0.fetcher.releases(&self.0.repo, own).await?;
        // The signed list of withdrawn versions may be on a release further back than was read.
        if releases.len() >= PAGE && !releases.iter().any(|g| g.tag_name == withdrawn::WITHDRAWALS_TAG) {
            match self.0.fetcher.release_by_tag(&self.0.repo, withdrawn::WITHDRAWALS_TAG).await {
                Ok(list) => releases.push(list),
                Err(Error::NotFound) => {}
                Err(e) => {
                    tracing::warn!(cat = "update", error = %e, "the list of withdrawn versions could not be found")
                }
            }
        }
        if let Err(e) = self.read_withdrawals(&releases).await {
            tracing::warn!(cat = "update", error = %e, "the list of withdrawn versions could not be read");
        }
        let s = self.lock();
        let withdrawn = s.withdrawn.as_ref();
        let dev = self.0.fetcher.is_development();
        Ok(latest(&releases, &self.0.current, follows, self.0.platform, withdrawn, dev))
    }

    /// Looks for a newer signed list among the releases. One that is missing or stale changes nothing, and a bad one
    /// is reported and changes nothing either.
    async fn read_withdrawals(&self, releases: &[GhRelease]) -> Result<(), Error> {
        let asset = withdrawn::list_asset();
        let (mut list_url, mut sig_url) = (None, None);
        for g in releases.iter().filter(|g| g.tag_name == withdrawn::WITHDRAWALS_TAG) {
            for a in &g.assets {
                if a.name == asset {
                    list_url = Some(a.browser_download_url.clone());
                } else if a.name == format!("{asset}.sig") {
                    sig_url = Some(a.browser_download_url.clone());
                }
            }
        }
        let (Some(list_url), Some(sig_url)) = (list_url, sig_url) else { return Ok(()) };
        let list = self.0.fetcher.small(&list_url, withdrawn::MAX_LIST_BYTES).await?;
        let sig = self.0.fetcher.small(&sig_url, MAX_SIG_BYTES).await?;
        let kept = self.lock().withdrawn.clone();
        if let Some(newer) = withdrawn::take(&list, &sig, &self.0.keys, kept.as_ref())? {
            let mut s = self.lock();
            if let Some(file) = &s.withdrawn_file {
                withdrawn::save(file, &newer)?;
            }
            s.withdrawn = Some(newer);
        }
        Ok(())
    }

    /// Looks at once, whatever the last check said (but not through a rate limit): the answer says whether a newer
    /// release exists. Nothing is installed.
    pub async fn check_now(&self) -> Status {
        self.check(Duration::ZERO).await
    }

    /// Checks two minutes after start and then every 12 hours while `enabled()` says automatic checks are on. It
    /// sleeps until due: nothing wakes in between.
    /// `found` hears of the newer version there is, after every check that knows of one.
    pub async fn run<F: Future<Output = ()>>(&self, enabled: impl Fn() -> bool, found: impl Fn(String) -> F) {
        self.run_every(
            Duration::from_secs(2 * 60),
            Duration::from_secs(12 * 60 * 60),
            Duration::from_secs(6 * 60 * 60),
            enabled,
            found,
        )
        .await;
    }

    /// [`Updater::run`] with its times given: the wait before the first check, the wait between checks, and how long
    /// an answer is reused.
    pub async fn run_every<F: Future<Output = ()>>(
        &self,
        first: Duration,
        every: Duration,
        reuse: Duration,
        enabled: impl Fn() -> bool,
        found: impl Fn(String) -> F,
    ) {
        let mut wait = first;
        loop {
            tokio::time::sleep(wait).await;
            wait = every;
            if enabled() && valid(&self.0.current) {
                self.check(reuse).await;
                if let Some(version) = self.available() {
                    found(version).await;
                }
            }
        }
    }

    /// Says why this copy can't replace its own files, or "".
    fn cannot_apply(&self) -> String {
        let i = &self.0;
        if i.restart.is_none() {
            return "This server can't restart itself.".into();
        }
        if i.container {
            return "This server runs in a container: pull the new image and recreate the container.".into();
        }
        let mac = "On a Mac, the new version comes as an installer: download it, then open it. Your library and settings are kept.";
        if i.platform.os == "darwin" {
            return mac.into();
        }
        let kept = "Your library and settings are kept.";
        match self.kind() {
            Kind::Deb => {
                return format!(
                    "This copy was installed with a .deb package, which your package manager looks after. Download the new one here, then install it with apt as the computer's administrator. {kept}"
                );
            }
            Kind::Rpm => {
                return format!(
                    "This copy was installed with an .rpm package, which your package manager looks after. Download the new one here, then install it with dnf as the computer's administrator. {kept}"
                );
            }
            Kind::FreeBsdPkg => {
                return format!(
                    "This copy was installed with a FreeBSD package, which pkg looks after. Download the new one here, then install it with pkg add as root. {kept}"
                );
            }
            Kind::Pkg => return mac.into(),
            Kind::AppImage => {
                return format!(
                    "This copy is an AppImage: one file that can't change itself. Download the new one here, make it executable and run it in place of this one. {kept}"
                );
            }
            Kind::Flatpak => {
                return format!(
                    "This copy is a Flatpak, which flatpak looks after. Download the new one here, then install it with flatpak install. {kept}"
                );
            }
            Kind::Snap => {
                return format!(
                    "This copy is a Snap, which snap looks after. Download the new one here, then install it with snap install as the computer's administrator. {kept}"
                );
            }
            Kind::Msi | Kind::Archive => {}
            Kind::Source => {
                return "This copy wasn't installed from a release package, so it can't replace its own files.".into();
            }
        }
        if !file_exists(&i.dir.join("bin").join(layout::exe(layout::SERVER_COMMAND))) {
            return "This copy wasn't installed from a release package, so it can't replace its own files.".into();
        }
        if i.protect.iter().any(|p| within(&i.dir, p)) {
            return "The program folder is also the data folder, so the update can't safely replace files there."
                .into();
        }
        if !writable(&i.dir) {
            return if i.platform.os == "windows" {
                format!(
                    "Windows protects the program folder ({}), so this copy can't replace its own files. Download the new installer and run it: it updates in place and keeps your library and settings.",
                    i.dir.display()
                )
            } else {
                format!(
                    "WittyMediaServer can't write to its program folder ({}). Unpack the new package and run its install.sh as root.",
                    i.dir.display()
                )
            };
        }
        String::new()
    }

    /// The image a container pulls to update: each channel's newest has a tag of its own (release.yml).
    pub(crate) fn docker_image(&self, follows: Channel) -> String {
        let tag = if follows == Channel::Stable { "latest" } else { follows.as_str() };
        format!("ghcr.io/wittywilla/wittymediaserver:{tag}")
    }

    /// Starts installing the newest release in the background. Progress is in [`Updater::status`]; on success the
    /// restart callback is called. Needs a running tokio runtime.
    pub fn apply(&self) -> Result<(), Error> {
        let rel = {
            let mut s = self.lock();
            if s.busy {
                return Err(Error::say("An update is already being installed."));
            }
            let Some(rel) = s.rel.clone() else {
                return Err(Error::say("No newer version is known. Check for updates first."));
            };
            let why = self.cannot_apply();
            if !why.is_empty() {
                return Err(Error::Message(why));
            }
            if !rel.signed() {
                return Err(Error::say("This release is not signed, so it can't be installed from here."));
            }
            s.busy = true;
            s.status.phase = Phase::Downloading;
            s.status.error = None;
            s.status.done = 0;
            s.status.total = rel.archive.size;
            rel
        };
        tracing::info!(cat = "update", version = %rel.version, current = %self.0.current, "the update started");
        let me = self.clone();
        tokio::spawn(async move {
            let result = me.install(&rel).await;
            let failed = {
                let mut s = me.lock();
                s.busy = false;
                match &result {
                    Err(e) => {
                        s.status.phase = Phase::Failed;
                        s.status.error = Some(e.to_string());
                    }
                    Ok(()) => s.status.phase = Phase::Restarting,
                }
                result.is_err()
            };
            match result {
                Err(e) => {
                    let _ = failed;
                    tracing::error!(cat = "update", error = %e, "the update failed");
                }
                Ok(()) => {
                    me.report("Installed. The server is restarting.", 0, 0);
                    tracing::info!(cat = "update", "the update is installed; restarting");
                    // Let Settings see "restarting" before the server goes away.
                    tokio::time::sleep(me.0.restart_delay).await;
                    if let Some(restart) = &me.0.restart {
                        restart();
                    }
                }
            }
        });
        Ok(())
    }

    fn phase(&self, phase: Phase, words: &'static str) {
        self.lock().status.phase = phase;
        self.report(words, 0, 0);
    }

    /// Fetches the checksum list and its signature, checks them, and returns the signed digest for `file`.
    pub(crate) async fn signed_digest(&self, rel: &Release, file: &str) -> Result<String, Error> {
        let sums = self
            .0
            .fetcher
            .small(&rel.sums.url, MAX_SUMS_BYTES)
            .await
            .map_err(|e| Error::Message(format!("The checksums: {e}")))?;
        let sig = self
            .0
            .fetcher
            .small(&rel.sig.url, MAX_SIG_BYTES)
            .await
            .map_err(|e| Error::Message(format!("The signature: {e}")))?;
        verify_sums(&sums, &sig, &self.0.keys)?;
        let list = parse_sums(&sums)?;
        list.get(file)
            .cloned()
            .ok_or_else(|| Error::Message(format!("The signed checksum list has no entry for {file}.")))
    }

    async fn install(&self, rel: &Release) -> Result<(), Error> {
        let dir = self.0.dir.clone();
        let stage = dir.join(STAGE_DIR);
        if std::fs::symlink_metadata(&stage).is_ok_and(|m| !m.is_dir()) {
            return Err(Error::Message(format!("{} is in the way.", stage.display())));
        }
        // Leftovers of an earlier try (not the list of files to remove).
        let work = stage.join("work");
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work)?;
        let result = self.install_in(rel, &dir, &work).await;
        let _ = std::fs::remove_dir_all(&work);
        result
    }

    async fn install_in(&self, rel: &Release, dir: &Path, work: &Path) -> Result<(), Error> {
        // 1. The checksum list and its signature, checked before anything else.
        self.phase(Phase::Verifying, "Checking its signature");
        let want = self.signed_digest(rel, &rel.archive.name).await?;

        // 2. The package, hashed while it downloads.
        self.phase(Phase::Downloading, "Downloading");
        let archive = work.join(&rel.archive.name);
        let me = self.clone();
        self.download(&rel.archive, &archive, &want, move |n| {
            let (done, total) = {
                let mut s = me.lock();
                s.status.done += n;
                (s.status.done, s.status.total)
            };
            me.report("Downloading", done, total);
        })
        .await?;

        // 3. Unpack next to the program and swap the files in.
        self.phase(Phase::Installing, "Installing");
        let new_dir = work.join("new");
        let (a, n) = (archive.clone(), new_dir.clone());
        tokio::task::spawn_blocking(move || extract(&a, &n, 2 * MAX_ARCHIVE))
            .await
            .map_err(|e| Error::Message(format!("Unpacking stopped: {e}")))?
            .map_err(|e| Error::Message(format!("Unpacking: {e}")))?;
        let _ = std::fs::remove_file(&archive);
        // A package without bin/wittymediaserver isn't one of ours.
        let exe = Path::new("bin").join(layout::exe(layout::SERVER_COMMAND));
        if !file_exists(&new_dir.join(&exe)) {
            return Err(Error::Message(format!("The package has no {}.", exe.display())));
        }
        let (d, n, p) = (dir.to_path_buf(), new_dir, self.0.protect.clone());
        let olds = tokio::task::spawn_blocking(move || swap(&d, &n, &p))
            .await
            .map_err(|e| Error::Message(format!("Installing stopped: {e}")))??;
        if let Err(e) = record_old(dir, &olds) {
            tracing::warn!(cat = "update", error = %e, "could not list the old files to remove");
        }
        crate::platform::note_installed(dir, &rel.version);
        Ok(())
    }

    /// Saves an asset to `dst` as it comes, hashing it, and checks its SHA-256 against `want`.
    pub(crate) async fn download(
        &self,
        asset: &crate::release::Asset,
        dst: &Path,
        want: &str,
        got: impl Fn(u64),
    ) -> Result<(), Error> {
        use sha2::{Digest, Sha256};
        let mut res =
            self.0.fetcher.download(&asset.url).await.map_err(|e| Error::Message(format!("The download: {e}")))?;
        let limit = if asset.size > 0 && asset.size < MAX_ARCHIVE { asset.size } else { MAX_ARCHIVE };
        if res.content_length().is_some_and(|n| n > limit) {
            return Err(Error::say("The download: the file is larger than the release says."));
        }
        let mut file = tokio::fs::File::create(dst).await?;
        let mut hash = Sha256::new();
        let mut total = 0u64;
        while let Some(chunk) = res.next_chunk().await? {
            total += chunk.len() as u64;
            if total > limit {
                return Err(Error::say("The download: the file is larger than the release says."));
            }
            hash.update(&chunk);
            file.write_all(&chunk).await?;
            got(chunk.len() as u64);
        }
        file.flush().await?;
        drop(file);
        if data_encoding::HEXLOWER.encode(&hash.finalize()) != want {
            let _ = std::fs::remove_file(dst);
            return Err(Error::ChecksumMismatch(asset.name.clone()));
        }
        Ok(())
    }
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".wms-write-test-{}", std::process::id()));
    match std::fs::File::create(&probe) {
        Ok(_) => std::fs::remove_file(&probe).is_ok(),
        Err(_) => false,
    }
}
