// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a running server needs of backups: one job at a time and how it's going, the schedule in the settings, short
//! download links, uploads, and the folder backups are kept in. Rules stay in the other modules; this keeps what has to
//! be remembered between requests. Nothing here runs until something is asked of it, except [`Service::serve`], which
//! sleeps until a scheduled backup is due and does nothing at all when there is no schedule.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use tokio::{io::AsyncWriteExt, sync::Notify};
use wms_db::Db;

use crate::{
    Error, FolderRules, Folders, Hooks, Info, Inspection, ModuleFiles, ModulesTold, Options, Part, PartSize, Request,
    RestoreResult, SafetyCopy, StageOptions, Step,
    schedule::{self, Change, Jobs, Ran, Schedule, Store},
};

/// How long a download link works.
const LINK_LIFE: Duration = Duration::from_secs(10 * 60);
/// How long a checked backup waits to be restored. A check holds an unpacked copy.
const INSPECTION_LIFE: Duration = Duration::from_secs(60 * 60);
/// How many uploads can wait at once from someone with no account.
const FIRST_RUN_UPLOADS: usize = 3;
/// The start of an uploaded backup's name.
pub const UPLOAD_PREFIX: &str = "wms-backup-upload-";
/// The setting that holds the folder an administrator chose for backups.
const FOLDER_SETTING: &str = "backup-folder";

/// What a running job is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    /// Making a backup.
    Create,
    /// Checking one.
    Inspect,
    /// Unpacking one to be brought in at the next start.
    Restore,
}

impl JobKind {
    /// The word apps use.
    pub fn word(self) -> &'static str {
        match self {
            JobKind::Create => "create",
            JobKind::Inspect => "inspect",
            JobKind::Restore => "restore",
        }
    }
}

/// The job going, or the one that went last.
#[derive(Debug, Clone, Default)]
pub struct Job {
    /// What it is.
    pub kind: Option<JobKind>,
    /// Whether it's going now.
    pub running: bool,
    /// The stage, in words.
    pub phase: String,
    /// Bytes done.
    pub done: u64,
    /// Bytes expected, or 0 when not known.
    pub total: u64,
    /// The file it's on.
    pub item: String,
    /// Why it failed.
    pub error: String,
    /// The backup is protected and the password was missing or wrong.
    pub needs_password: bool,
    /// The backup won't be used.
    pub refused: bool,
    /// The backup it made or looked at.
    pub file: String,
    /// What it did, in words.
    pub result: String,
    /// What was left out, and why.
    pub problems: Vec<String>,
    /// The server restarts to bring a restore in.
    pub restarting: bool,
}

/// There is a job already.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("A backup or restore is already running.")]
pub struct Busy;

/// What to make.
#[derive(Debug, Clone, Default)]
pub struct CreateRequest {
    /// The parts, already checked.
    pub parts: Vec<String>,
    /// Protects the backup.
    pub password: Option<String>,
}

/// Folders a chosen backup folder can't be in, as the server knows them.
#[derive(Debug, Clone)]
pub struct Rules {
    /// The program, cache, image, transcode and log folders.
    pub protect: Vec<PathBuf>,
    /// How much room an upload leaves on its drive.
    pub free_floor: u64,
}

impl Rules {
    /// These folders are protected, and uploads leave 2 GB.
    pub fn new(protect: Vec<PathBuf>) -> Rules {
        Rules { protect, free_floor: 2 << 30 }
    }
}

/// Everything the backups page shows.
#[derive(Debug)]
pub struct View {
    /// What a backup can hold.
    pub parts: &'static [Part],
    /// The backups kept.
    pub files: Vec<Info>,
    /// Where new ones go.
    pub folder: PathBuf,
    /// The folder an administrator chose, if any.
    pub chosen: Option<PathBuf>,
    /// The data folder's own.
    pub default_folder: PathBuf,
    /// Why a backup can't be made in the chosen folder now.
    pub folder_problem: Option<String>,
    /// The schedule.
    pub schedule: Schedule,
    /// When the last scheduled backup was made.
    pub last_auto: Option<i64>,
    /// Why the last one failed.
    pub last_error: Option<String>,
    /// The job going or last done.
    pub job: Job,
    /// A checked backup waiting to be restored.
    pub inspection: Option<Arc<Inspection>>,
    /// A restore waiting for the next start.
    pub pending: Option<Request>,
    /// How the last restore went.
    pub last: Option<RestoreResult>,
    /// What earlier restores replaced.
    pub safety: Vec<SafetyCopy>,
}

type Observer = Arc<dyn Fn(&Step) + Send + Sync>;

#[derive(Default)]
struct State {
    job: Job,
    stop: Option<Arc<AtomicBool>>,
    inspection: Option<(Arc<Inspection>, Instant)>,
}

struct Inner {
    db: Db,
    base: Folders,
    version: String,
    rules: Rules,
    cache: Arc<Cache>,
    poke: Arc<Notify>,
    state: Mutex<State>,
    links: Mutex<HashMap<String, (String, Instant)>>,
    scheduled: Mutex<Option<Slot>>,
    modules: OnceLock<Arc<dyn ModulesTold>>,
    failing: OnceLock<Failing>,
}

/// Hears when scheduled backups begin to fail, with why, and when one worked again.
pub type Failing = Box<dyn Fn(Option<&str>) + Send + Sync>;

/// The backups of a running server. Cloning it is cheap.
#[derive(Clone)]
pub struct Service {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Service {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Service")
    }
}

/// The few settings backups keep, read once and written through to the database.
struct Cache {
    db: Db,
    values: Mutex<HashMap<String, String>>,
}

const KEPT: [&str; 6] = [
    schedule::SCHEDULE_SETTING,
    schedule::KEY_SETTING,
    schedule::LAST_SETTING,
    schedule::SINCE_SETTING,
    schedule::LAST_ERROR_SETTING,
    FOLDER_SETTING,
];

impl Cache {
    fn get(&self, key: &str) -> Option<String> {
        self.values.lock().unwrap_or_else(PoisonError::into_inner).get(key).cloned()
    }

    fn put(&self, pairs: impl IntoIterator<Item = (String, String)>) {
        self.values.lock().unwrap_or_else(PoisonError::into_inner).extend(pairs);
    }
}

async fn persist(db: &Db, pairs: Vec<(String, String)>) -> Result<(), wms_db::Error> {
    db.write(move |tx| {
        for (key, value) in pairs {
            let sql = "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
            tx.execute(sql, [key, value])?;
        }
        Ok::<(), wms_db::Error>(())
    })
    .await
}

/// What the schedule's loop reads and writes: the cache, and the database behind it.
impl Store for Cache {
    fn get(&self, key: &str) -> Option<String> {
        Cache::get(self, key)
    }

    fn set(&self, key: &str, value: &str) -> Result<(), Error> {
        self.put([(key.to_owned(), value.to_owned())]);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let (db, pair) = (self.db.clone(), vec![(key.to_owned(), value.to_owned())]);
            runtime.spawn(async move {
                if let Err(error) = persist(&db, pair).await {
                    tracing::warn!(%error, "a backup setting couldn't be kept");
                }
            });
        }
        Ok(())
    }
}

/// Changes made to the settings that aren't kept until they have all been written.
struct Overlay<'a> {
    cache: &'a Cache,
    writes: Mutex<HashMap<String, String>>,
}

impl Store for Overlay<'_> {
    fn get(&self, key: &str) -> Option<String> {
        let written = self.writes.lock().unwrap_or_else(PoisonError::into_inner).get(key).cloned();
        written.or_else(|| self.cache.get(key))
    }

    fn set(&self, key: &str, value: &str) -> Result<(), Error> {
        self.writes.lock().unwrap_or_else(PoisonError::into_inner).insert(key.into(), value.into());
        Ok(())
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Service {
    /// Reads the backup settings. `base` says where the data folder and images are; the folder an administrator chose
    /// is read from the settings.
    pub async fn open(db: Db, base: Folders, server_version: &str, rules: Rules) -> Result<Service, Error> {
        let read = db.read(|c| {
            let mut found = Vec::new();
            let mut query = c.prepare_cached("SELECT value FROM settings WHERE key = ?1")?;
            for key in KEPT {
                let value: Option<String> =
                    wms_db::rusqlite::OptionalExtension::optional(query.query_row([key], |r| r.get::<_, String>(0)))?;
                if let Some(value) = value {
                    found.push((key.to_owned(), value));
                }
            }
            Ok::<_, wms_db::Error>(found)
        });
        let found = read.await?;
        let cache = Arc::new(Cache { db: db.clone(), values: Mutex::new(found.into_iter().collect()) });
        Ok(Service {
            inner: Arc::new(Inner {
                db,
                base,
                version: server_version.to_owned(),
                rules,
                cache,
                poke: Arc::new(Notify::new()),
                state: Mutex::new(State::default()),
                links: Mutex::new(HashMap::new()),
                scheduled: Mutex::new(None),
                modules: OnceLock::new(),
                failing: OnceLock::new(),
            }),
        })
    }

    /// The modules to tell before a backup is made. Given once, when they run.
    pub fn tell_modules(&self, modules: Arc<dyn ModulesTold>) {
        let _ = self.inner.modules.set(modules);
    }

    /// Who hears when scheduled backups begin to fail, and when one worked again. Given once.
    pub fn on_failing(&self, hears: impl Fn(Option<&str>) + Send + Sync + 'static) {
        let _ = self.inner.failing.set(Box::new(hears));
    }

    /// Where backups are, with the folder an administrator chose.
    pub fn folders(&self) -> Folders {
        self.inner.folders()
    }

    /// Everything the backups page shows.
    pub async fn view(&self) -> Result<View, Error> {
        // Before the files: a job that has finished here has left all of its files by the time they are read.
        let job = lock(&self.inner.state).job.clone();
        let inspection = self.inspection();
        let inner = self.inner.clone();
        let blocking = tokio::task::spawn_blocking(move || {
            let f = inner.folders();
            let problem = f.store_ready().err().map(|e| e.to_string());
            (crate::list(&f), crate::pending(&f), crate::last(&f), crate::safety_copies(&f), problem, f)
        });
        let (files, pending, last, safety, folder_problem, f) =
            blocking.await.map_err(|_| Error::Failed("It broke off.".into()))?;
        let cache = &self.inner.cache;
        Ok(View {
            parts: crate::parts(),
            files,
            folder: f.archive_dir(),
            chosen: f.store.clone(),
            default_folder: f.dir(),
            folder_problem,
            schedule: schedule::load(cache.as_ref()),
            last_auto: cache.get(schedule::LAST_SETTING).and_then(|v| v.parse().ok()).filter(|n: &i64| *n > 0),
            last_error: cache.get(schedule::LAST_ERROR_SETTING).filter(|v| !v.is_empty()),
            job,
            inspection,
            pending,
            last,
            safety,
        })
    }

    /// About how large each part is.
    pub async fn estimate(&self) -> Result<Vec<PartSize>, Error> {
        let f = self.folders();
        tokio::task::spawn_blocking(move || crate::estimate(&f))
            .await
            .map_err(|_| Error::Failed("It broke off.".into()))
    }

    /// Finds a backup by name.
    pub fn archive_path(&self, name: &str) -> Result<PathBuf, Error> {
        self.folders().path_of(name)
    }

    /// Removes a backup for good.
    pub fn delete(&self, name: &str) -> Result<(), Error> {
        crate::delete(&self.folders(), name)
    }

    /// Whether a job is going.
    pub fn busy(&self) -> bool {
        lock(&self.inner.state).job.running
    }

    /// Takes the one slot for a job, or says one is going.
    pub fn claim(&self, kind: JobKind) -> Result<Slot, Busy> {
        let mut st = lock(&self.inner.state);
        if st.job.running {
            return Err(Busy);
        }
        let stop = Arc::new(AtomicBool::new(false));
        st.stop = Some(stop.clone());
        st.job = Job { kind: Some(kind), running: true, phase: "Starting".into(), ..Job::default() };
        Ok(Slot { inner: self.inner.clone(), stop, done: false })
    }

    /// Asks the running job to stop at its next safe place. Fine when nothing runs.
    pub fn cancel_job(&self) {
        if let Some(stop) = &lock(&self.inner.state).stop {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// Whether a restore is being unpacked.
    pub fn unpacking(&self) -> bool {
        let st = lock(&self.inner.state);
        st.job.running && st.job.kind == Some(JobKind::Restore)
    }

    /// Takes back a restore waiting for the next start, and says if there was one.
    pub fn take_back_restore(&self) -> Result<bool, Error> {
        crate::cancel(&self.folders())
    }

    /// Asks the next start to put a safety copy back.
    pub fn ask_undo(&self, copy: &str) -> Result<(), Error> {
        crate::ask_undo(&self.folders(), copy)
    }

    /// Has the modules close their files, for data that is put back at the next start. When one says no, what was
    /// asked for is taken back.
    pub async fn close_modules(&self) -> Result<(), Error> {
        self.inner.restoring().await
    }

    /// Makes a backup. The slot is let go when it's done.
    pub async fn create(
        &self,
        slot: Slot,
        request: CreateRequest,
        observer: Option<Observer>,
    ) -> Result<String, Error> {
        let (folders, version, hooks) = (self.folders(), self.inner.version.clone(), slot.hooks(observer));
        let parts = request.parts.clone();
        let module_files = self.inner.told(&parts).await;
        let work = tokio::task::spawn_blocking(move || {
            crate::create(Options {
                folders: Some(folders),
                parts: request.parts,
                password: request.password,
                server_version: version,
                module_files,
                hooks,
                ..Options::default()
            })
        });
        let made =
            work.await.unwrap_or_else(|_| Err(Error::Failed("It broke off. The server's log has the details.".into())));
        self.inner.told_after(&parts, made.is_ok()).await;
        match made {
            Ok((path, manifest)) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let size = std::fs::metadata(&path).map_or(0, |m| m.len());
                tracing::info!(%name, bytes = size, protected = manifest.protected, "a backup was made");
                let result = backed_up(manifest.files.len());
                let said = result.clone();
                slot.finish(move |job| {
                    job.file = name;
                    job.result = said;
                });
                Ok(result)
            }
            Err(error) => {
                if !matches!(error, Error::Cancelled) {
                    tracing::error!(%error, "a backup failed");
                }
                slot.fail(&error);
                Err(error)
            }
        }
    }

    /// Checks a backup from end to end. What it found is kept to be restored, for an hour.
    pub async fn inspect(
        &self,
        slot: Slot,
        file: &str,
        password: Option<String>,
        observer: Option<Observer>,
    ) -> Result<(), Error> {
        let path = self.archive_path(file)?;
        let old = lock(&self.inner.state).inspection.take();
        drop(old);
        slot.update(|job| job.file = file.to_owned());
        let (folders, hooks) = (self.folders(), slot.hooks(observer));
        // Every area that has started on this server's database: what the restore builds the new one from.
        let areas = self.inner.db.areas();
        let work =
            tokio::task::spawn_blocking(move || crate::inspect(&path, password.as_deref(), &folders, &areas, &hooks));
        let checked =
            work.await.unwrap_or_else(|_| Err(Error::Failed("It broke off. The server's log has the details.".into())));
        match checked {
            Ok(inspection) => {
                lock(&self.inner.state).inspection = Some((Arc::new(inspection), Instant::now()));
                let file = file.to_owned();
                slot.finish(move |job| job.file = file);
                Ok(())
            }
            Err(error) => {
                if matches!(error, Error::Refused { .. }) {
                    tracing::warn!(%file, why = %error, "a backup was refused");
                    // What was only just uploaded to be checked doesn't stay on this server.
                    if file.starts_with(UPLOAD_PREFIX)
                        && let Err(gone) = self.delete(file)
                    {
                        tracing::warn!(%file, error = %gone, "a refused upload couldn't be removed");
                    }
                }
                slot.fail(&error);
                Err(error)
            }
        }
    }

    /// The backup that was checked, if it's still waiting.
    pub fn inspection(&self) -> Option<Arc<Inspection>> {
        let mut st = lock(&self.inner.state);
        if st.inspection.as_ref().is_some_and(|(_, at)| at.elapsed() > INSPECTION_LIFE) && !st.job.running {
            st.inspection = None;
        }
        st.inspection.as_ref().map(|(i, _)| i.clone())
    }

    /// Unpacks the checked backup beside the data, and asks for it to be brought in at the next start.
    pub async fn restore(&self, slot: Slot, parts: Vec<String>, observer: Option<Observer>) -> Result<Request, Error> {
        let Some(inspection) = self.inspection() else {
            slot.fail(&Error::Failed("Check the backup first.".into()));
            return Err(Error::Failed("Check the backup first.".into()));
        };
        let (folders, hooks) = (self.folders(), slot.hooks(observer));
        let work = tokio::task::spawn_blocking(move || inspection.stage(&folders, &StageOptions { parts, hooks }));
        let staged =
            work.await.unwrap_or_else(|_| Err(Error::Failed("It broke off. The server's log has the details.".into())));
        match staged {
            Ok(request) => {
                if request.parts.iter().any(|p| p == crate::parts::MODULES)
                    && let Err(error) = self.inner.restoring().await
                {
                    slot.fail(&error);
                    return Err(error);
                }
                lock(&self.inner.state).inspection = None;
                slot.finish(|job| {
                    job.result = "Ready. The server restarts to bring it in.".into();
                    job.restarting = true;
                });
                Ok(request)
            }
            Err(error) => {
                slot.fail(&error);
                Err(error)
            }
        }
    }

    /// Makes a short-lived address token for downloading one backup.
    pub fn link(&self, name: &str) -> Result<String, Error> {
        self.archive_path(name)?;
        let mut random = [0u8; 24];
        getrandom::fill(&mut random).map_err(|e| Error::Failed(e.to_string()))?;
        let token: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let mut links = lock(&self.inner.links);
        links.retain(|_, (_, until)| *until > Instant::now());
        links.insert(token.clone(), (name.to_owned(), Instant::now() + LINK_LIFE));
        Ok(token)
    }

    /// The backup a link is for, while the link works. `Ok(None)` when it has run out or never was.
    pub fn linked(&self, token: &str) -> Result<Option<(PathBuf, String)>, Error> {
        let name = {
            let links = lock(&self.inner.links);
            match links.get(token) {
                Some((name, until)) if *until > Instant::now() => name.clone(),
                _ => return Ok(None),
            }
        };
        Ok(Some((self.archive_path(&name)?, name)))
    }

    /// Changes the automatic backups. Keeping fewer than before removes backups at the next run, so the caller has
    /// confirmed that. Returns the schedule as kept.
    pub async fn save_schedule(&self, change: Change) -> Result<Schedule, Error> {
        let overlay = Overlay { cache: &self.inner.cache, writes: Mutex::new(HashMap::new()) };
        let kept = schedule::save(&overlay, change, crate::create::now())?;
        let writes = std::mem::take(&mut *lock(&overlay.writes));
        persist(&self.inner.db, writes.clone().into_iter().collect()).await?;
        self.inner.cache.put(writes);
        self.inner.poke.notify_one();
        Ok(kept)
    }

    /// The schedule as kept.
    pub fn schedule(&self) -> Schedule {
        schedule::load(self.inner.cache.as_ref())
    }

    /// Chooses the folder backups are kept in. An empty one means the data folder's own.
    pub async fn set_folder(&self, folder: &str) -> Result<(), Error> {
        let read = self.inner.db.read(|c| {
            let mut query = c.prepare_cached("SELECT path FROM library_folders")?;
            let rows = query.query_map([], |r| r.get::<_, String>(0))?;
            Ok::<_, wms_db::Error>(rows.filter_map(Result::ok).map(PathBuf::from).collect::<Vec<_>>())
        });
        let media = read.await.unwrap_or_default();
        let rules =
            FolderRules { data: Some(self.inner.base.data.clone()), protect: self.inner.rules.protect.clone(), media };
        let typed = folder.to_owned();
        let checked = tokio::task::spawn_blocking(move || crate::check_folder(&typed, &rules))
            .await
            .map_err(|_| Error::Failed("It broke off.".into()))??;
        let value = checked.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        persist(&self.inner.db, vec![(FOLDER_SETTING.to_owned(), value.clone())]).await?;
        self.inner.cache.put([(FOLDER_SETTING.to_owned(), value)]);
        Ok(())
    }

    /// Starts an upload to be checked and restored. `first_run` is someone with no account, who may keep only a few
    /// waiting. The body stops at the free space on the drive less what the server keeps for itself.
    pub fn begin_upload(&self, first_run: bool, content_length: Option<u64>) -> Result<Upload, UploadError> {
        let dir = self.inner.base.dir();
        std::fs::create_dir_all(&dir)?;
        let limit = match free_bytes(&dir) {
            Some(free) => {
                let room = free.saturating_sub(self.inner.rules.free_floor);
                if room == 0 || content_length.is_some_and(|n| n > room) {
                    return Err(UploadError::NoRoom { free, floor: self.inner.rules.free_floor });
                }
                Some(room)
            }
            None => None,
        };
        if first_run && count_uploads(&dir) >= FIRST_RUN_UPLOADS {
            return Err(UploadError::TooMany);
        }
        let mut random = [0u8; 6];
        getrandom::fill(&mut random).map_err(|e| std::io::Error::other(e.to_string()))?;
        let unique: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let name = format!("{UPLOAD_PREFIX}{}-{unique}.zip", crate::create::stamp(crate::create::now()));
        let temp = tempfile::Builder::new().prefix(".backup-upload-").suffix(".tmp").tempfile_in(&dir)?;
        let (file, path) = temp.into_parts();
        Ok(Upload { file: tokio::fs::File::from_std(file), path, dst: dir.join(&name), name, limit, written: 0 })
    }

    /// Has the schedule look again when its next backup is due, as the server's clock was set to another zone.
    pub fn clock_changed(&self) {
        self.inner.poke.notify_one();
    }

    /// Runs the schedule for as long as it's awaited. With no schedule on it only waits.
    pub async fn serve(&self) {
        let leftovers = self.inner.clone();
        let _ = tokio::task::spawn_blocking(move || crate::clean_leftovers(&leftovers.folders())).await;
        let inner = self.inner.clone();
        let offset = || wms_settings::clock::now().offset().seconds();
        schedule::serve(
            self.inner.cache.clone(),
            move || inner.folders(),
            self.inner.version.clone(),
            self.inner.poke.clone(),
            offset,
            Arc::new(Scheduled(self.inner.clone())),
        )
        .await;
    }
}

impl Inner {
    fn folders(&self) -> Folders {
        let mut folders = self.base.clone();
        folders.store = self.cache.get(FOLDER_SETTING).filter(|v| !v.is_empty()).map(PathBuf::from);
        folders
    }
}

impl Inner {
    /// Tells the modules that a backup of these parts is about to be made, when it takes what they keep.
    async fn told(&self, parts: &[String]) -> Vec<ModuleFiles> {
        match self.modules.get() {
            Some(m) if parts.iter().any(|p| p == crate::parts::MODULES) => m.before_backup().await,
            _ => Vec::new(),
        }
    }

    /// Tells the same modules that it is over.
    async fn told_after(&self, parts: &[String], worked: bool) {
        if let Some(m) = self.modules.get().filter(|_| parts.iter().any(|p| p == crate::parts::MODULES)) {
            m.after_backup(worked).await;
        }
    }

    /// Has the modules close their files before a restore that is asked for. When one says no, it is taken back.
    async fn restoring(&self) -> Result<(), Error> {
        let Some(m) = self.modules.get() else { return Ok(()) };
        if let Err(why) = m.before_restore().await {
            tracing::warn!(why, "a module isn't ready for a restore");
            crate::cancel(&self.folders())?;
            return Err(Error::Failed(format!("Nothing was restored: {why}")));
        }
        Ok(())
    }
}

struct Scheduled(Arc<Inner>);

impl Jobs for Scheduled {
    fn begin(&self) -> Option<Hooks> {
        let service = Service { inner: self.0.clone() };
        let slot = service.claim(JobKind::Create).ok()?;
        let hooks = slot.hooks(None);
        *lock(&self.0.scheduled) = Some(slot);
        Some(hooks)
    }

    fn prepare<'a>(&'a self, parts: &'a [String]) -> Pin<Box<dyn Future<Output = Vec<ModuleFiles>> + Send + 'a>> {
        Box::pin(self.0.told(parts))
    }

    fn finished<'a>(&'a self, parts: &'a [String], worked: bool) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(self.0.told_after(parts, worked))
    }

    fn failing(&self, why: Option<&str>) {
        if let Some(hears) = self.0.failing.get() {
            hears(why);
        }
    }

    fn end(&self, outcome: Result<&Ran, &Error>) {
        let Some(slot) = lock(&self.0.scheduled).take() else { return };
        match outcome {
            Ok(ran) => {
                let name = ran.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let result = backed_up(ran.manifest.files.len());
                slot.finish(move |job| {
                    job.file = name;
                    job.result = result;
                });
            }
            Err(error) => slot.fail(error),
        }
    }
}

/// The one slot for a job. Dropping it without saying how it went marks the job failed.
pub struct Slot {
    inner: Arc<Inner>,
    stop: Arc<AtomicBool>,
    done: bool,
}

impl Slot {
    /// What reports the job's progress and lets it be stopped. `observer` hears every step too.
    pub fn hooks(&self, observer: Option<Observer>) -> Hooks {
        let (inner, again) = (self.inner.clone(), self.inner.clone());
        Hooks::default()
            .on_progress(move |step| {
                {
                    let mut st = lock(&inner.state);
                    st.job.phase.clone_from(&step.phase);
                    (st.job.done, st.job.total) = (step.done, step.total);
                    st.job.item.clone_from(&step.item);
                }
                if let Some(observer) = &observer {
                    observer(&step);
                }
            })
            .on_problem(move |file, why| lock(&again.state).job.problems.push(format!("{file}: {why}")))
            .stop_with(self.stop.clone())
    }

    /// What stops the job when set.
    pub fn stopper(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }

    fn update(&self, change: impl FnOnce(&mut Job)) {
        change(&mut lock(&self.inner.state).job);
    }

    /// Ends the job well.
    pub fn finish(mut self, change: impl FnOnce(&mut Job)) {
        self.end(change);
    }

    /// Gives the slot back as if the job had never been asked for.
    pub fn abandon(mut self) {
        self.end(|job| *job = Job::default());
    }

    /// Ends the job with why it didn't work.
    pub fn fail(mut self, error: &Error) {
        let words = match error {
            Error::Cancelled => "The job was stopped. Nothing was kept.".to_owned(),
            other => other.to_string(),
        };
        let (refused, needs) = (matches!(error, Error::Refused { .. }), error.is_wrong_password());
        self.end(move |job| {
            job.error = words;
            job.refused = refused;
            job.needs_password = needs;
        });
    }

    fn end(&mut self, change: impl FnOnce(&mut Job)) {
        self.done = true;
        let mut st = lock(&self.inner.state);
        st.job.running = false;
        st.job.phase.clear();
        st.job.item.clear();
        change(&mut st.job);
        st.stop = None;
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        if !self.done {
            self.end(|job| job.error = "It broke off. The server's log has the details.".into());
        }
    }
}

/// Why an upload can't be taken.
#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    /// The drive has no room.
    #[error(
        "There isn't room for this file: the drive has {} MB free, and the server keeps {} MB of that for itself.",
        free >> 20, floor >> 20
    )]
    NoRoom {
        /// Free bytes.
        free: u64,
        /// What the server keeps.
        floor: u64,
    },
    /// Someone with no account has left too many waiting.
    #[error("There are already backups waiting here. Restore one, or remove them from the backups folder.")]
    TooMany,
    /// The body stopped before its end.
    #[error("The upload stopped part way.")]
    Stopped,
    /// The folder or file couldn't be used.
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// A backup being received, a piece at a time, into a temporary file beside where it will stay. Dropping it removes
/// the file.
pub struct Upload {
    file: tokio::fs::File,
    path: tempfile::TempPath,
    dst: PathBuf,
    name: String,
    limit: Option<u64>,
    written: u64,
}

impl Upload {
    /// Adds the next piece. Past the room there is, it refuses.
    pub async fn write(&mut self, chunk: &[u8]) -> Result<(), UploadError> {
        self.written += chunk.len() as u64;
        if let Some(room) = self.limit
            && self.written > room
        {
            return Err(UploadError::NoRoom { free: room, floor: 0 });
        }
        self.file.write_all(chunk).await?;
        Ok(())
    }

    /// Keeps it under its own name: the name and the size.
    pub async fn finish(mut self) -> Result<(String, u64), UploadError> {
        self.file.flush().await?;
        self.file.sync_all().await?;
        let Upload { path, dst, name, written, .. } = self;
        path.persist(&dst).map_err(|e| e.error)?;
        tracing::info!(%name, bytes = written, "a backup was uploaded");
        Ok((name, written))
    }
}

fn count_uploads(dir: &Path) -> usize {
    let Ok(read) = std::fs::read_dir(dir) else { return 0 };
    read.filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with(UPLOAD_PREFIX) && e.path().is_file())
        .count()
}

/// Free bytes on the drive holding `dir`; `None` where this can't ask.
fn free_bytes(dir: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        let s = rustix::fs::statvfs(dir).ok()?;
        Some(s.f_bavail.saturating_mul(s.f_frsize))
    }
    #[cfg(windows)]
    {
        // The disk whose mount point is the longest start of the folder's real path. `canonicalize` gives
        // `\\?\C:\...`, which the disk list writes as `C:\`.
        let real = std::fs::canonicalize(dir).ok()?;
        let text = real.to_str()?;
        let plain = match text.strip_prefix(r"\\?\UNC\") {
            Some(rest) => format!(r"\\{rest}"),
            None => text.strip_prefix(r"\\?\").unwrap_or(text).to_owned(),
        };
        let disks =
            sysinfo::Disks::new_with_refreshed_list_specifics(sysinfo::DiskRefreshKind::nothing().with_storage())
                .ok()?;
        disks
            .iter()
            .filter(|d| Path::new(&plain).starts_with(d.mount_point()))
            .max_by_key(|d| d.mount_point().as_os_str().len())
            .map(|d| d.available_space())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = dir;
        None
    }
}
/// What a finished backup says.
fn backed_up(files: usize) -> String {
    if files == 1 { "Backed up 1 file.".into() } else { format!("Backed up {files} files.") }
}
