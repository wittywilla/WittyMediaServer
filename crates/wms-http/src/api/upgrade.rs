// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Bringing an earlier (Go) server's data over during first-time setup.
//!
//! Nothing about that data is told, and none of it is given out, without the setup code, which is checked and counted
//! like a password. It works only while this server has no account. The old files are only read: a copy of them in
//! `from-go` of the data folder is what is looked at, and it goes once the import is done.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use axum::response::Response;
use http::{HeaderValue, StatusCode, header};
use wms_api::{Outcome, Problem, server::UpgradeApi};
use wms_core as core;
use wms_library as lib;
use wms_pictures::ImageCache;

use super::*;
use crate::{App, Caller};

/// The folder in the data folder that the copy of the old data is kept in.
const SCRATCH: &str = "from-go";

/// The old database as read, and the copy of it that was read.
#[derive(Debug)]
struct Read {
    /// `None` when it couldn't be read: the copy, if one was made, can still be downloaded.
    old: Option<Arc<lib::OldServer>>,
    problem: Option<String>,
}

#[derive(Debug, Clone, Default)]
enum Job {
    #[default]
    Waiting,
    Running {
        step: UpgradeStep,
        done: i32,
        total: i32,
    },
    Done(Box<UpgradeReport>),
    Failed(String),
}

/// What is known of the old data, and how bringing it over goes.
#[derive(Debug, Default)]
pub(crate) struct Upgrading {
    /// The data folder, and the port this server answers on.
    place: Option<(PathBuf, u16)>,
    read: tokio::sync::Mutex<Option<Arc<Read>>>,
    job: Mutex<Job>,
}

impl Upgrading {
    pub(crate) fn new(data: PathBuf, port: u16) -> Upgrading {
        Upgrading { place: Some((data, port)), ..Upgrading::default() }
    }

    fn job(&self) -> Job {
        self.job.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn set(&self, job: Job) {
        *self.job.lock().unwrap_or_else(PoisonError::into_inner) = job;
    }

    /// Marks the job as running, unless it is already.
    fn begin(&self) -> bool {
        let mut job = self.job.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*job, Job::Running { .. } | Job::Done(_)) {
            return false;
        }
        *job = Job::Running { step: UpgradeStep::Starting, done: 0, total: 0 };
        true
    }

    async fn read(&self, data: &Path) -> Result<Arc<Read>, Problem> {
        let mut kept = self.read.lock().await;
        if let Some(read) = &*kept {
            return Ok(Arc::clone(read));
        }
        let (data, into) = (data.to_owned(), data.join(SCRATCH));
        let read = tokio::task::spawn_blocking(move || match lib::read_old(&data, &into) {
            Ok((old, _)) => Read { old: Some(Arc::new(old)), problem: None },
            Err(why) => Read { old: None, problem: Some(unreadable(why)) },
        });
        let read = Arc::new(read.await.map_err(|e| Problem::internal(&e))?);
        *kept = Some(Arc::clone(&read));
        Ok(read)
    }
}

fn unreadable(why: lib::Unread) -> String {
    match why {
        lib::Unread::TooMuch => "The old database holds more than the server takes over.".into(),
        _ => "The old database can’t be read. It may be damaged. It is still where it was, unchanged.".into(),
    }
}

fn count(n: impl TryInto<i32>) -> i32 {
    n.try_into().unwrap_or(i32::MAX)
}

fn kind_of(word: &str) -> Option<core::LibraryKind> {
    core::LibraryKind::from_word(if word == "comics" { "books" } else { word })
}

fn told(old: &lib::OldServer) -> UpgradeOld {
    let name = core::upgrade_settings(&old.settings).into_iter().find(|(key, _)| *key == "server-name");
    let libraries = old.libraries.iter().map(|l| UpgradeLibrary {
        library: l.id.to_string(),
        name: l.name.clone(),
        kind: l.kind.clone(),
        supported: kind_of(&l.kind).is_some(),
        folders: l.folders.iter().map(|f| UpgradeFolder { there: Path::new(f).is_dir(), path: f.clone() }).collect(),
    });
    let admins = old.people.iter().filter(|p| p.admin);
    UpgradeOld {
        server_name: name.map_or_else(|| "WittyMediaServer".into(), |(_, name)| name),
        libraries: libraries.collect(),
        titles: count(old.title_count()),
        people: count(old.people.len()),
        administrators: admins.map(|p| UpgradeAdmin { person: p.id.to_string(), name: p.name.clone() }).collect(),
    }
}

/// What a start asks for, once looked over.
struct Asked {
    set: Vec<(&'static str, String)>,
    /// Written with the last step.
    last: Vec<(&'static str, String)>,
    add: Vec<(String, core::LibraryKind, Vec<String>)>,
    /// The old number of each library in `add`.
    old_ids: Vec<i64>,
    folders: HashMap<i64, Vec<(String, String)>>,
    left: Vec<String>,
}

fn looked_over(old: &lib::OldServer, body: &UpgradeStart) -> Asked {
    let mut set = if body.settings { core::upgrade_settings(&old.settings) } else { Vec::new() };
    // While the libraries are scanned nothing is written beside the media, which could overwrite what the old server
    // wrote there before it is taken over.
    let save = set.iter().find(|(k, _)| *k == "saveMetadata").map_or_else(|| "1".to_owned(), |(_, v)| v.clone());
    set.retain(|(k, _)| *k != "saveMetadata");
    set.push(("saveMetadata", "0".to_owned()));
    let mut asked = Asked {
        set,
        last: vec![("saveMetadata", save)],
        add: Vec::new(),
        old_ids: Vec::new(),
        folders: HashMap::new(),
        left: Vec::new(),
    };
    let left_out: Vec<&String> = body.leave_out.iter().flatten().collect();
    for library in old.libraries.iter().filter(|_| body.libraries) {
        let id = library.id.to_string();
        let Some(kind) = kind_of(&library.kind).filter(|_| !left_out.contains(&&id)) else {
            asked.left.push(library.name.clone());
            continue;
        };
        let now = |from: &String| {
            let moved = body.folders.iter().flatten().find(|m| m.library == id && &m.from == from);
            moved.map_or_else(|| from.clone(), |m| m.to.trim().to_owned())
        };
        let mut pairs: Vec<(String, String)> = library.folders.iter().map(|f| (f.clone(), now(f))).collect();
        pairs.retain(|(_, to)| Path::new(to).is_absolute() && Path::new(to).is_dir());
        if pairs.is_empty() && !kind.needs_no_folder() {
            asked.left.push(library.name.clone());
            continue;
        }
        let mut folders: Vec<String> = Vec::new();
        for (_, to) in &pairs {
            if !folders.iter().any(|f| Path::new(f) == Path::new(to)) {
                folders.push(to.clone());
            }
        }
        asked.add.push((library.name.clone(), kind, folders));
        asked.old_ids.push(library.id);
        asked.folders.insert(library.id, pairs);
    }
    asked
}

impl App {
    /// The data folder and port, when an earlier server's database is there.
    fn old_data(&self) -> Option<(PathBuf, u16)> {
        let (data, port) = self.upgrading.place.as_ref()?;
        lib::old_database(data).map(|_| (data.clone(), *port))
    }

    /// Whoever proves with the setup code that the old data is theirs, on a server with no account.
    async fn upgrader(&self, caller: &Caller) -> Result<(PathBuf, u16), Problem> {
        self.proven(caller)?;
        if !self.core.setup_required().await.map_err(problem)? {
            return Err(Problem::new(StatusCode::CONFLICT, "conflict", "This server is set up already"));
        }
        self.old_data().ok_or_else(Problem::not_found)
    }

    /// The setup code, always asked for here, at the server's own computer too.
    fn proven(&self, caller: &Caller) -> Result<(), Problem> {
        let code = caller.setup_code.as_deref().ok_or_else(|| problem(core::Error::SetupCode))?;
        self.core.check_setup_code(code, caller.origin.address).map_err(problem)
    }

    async fn bring_over(
        &self,
        data: PathBuf,
        port: u16,
        read: Arc<Read>,
        body: UpgradeStart,
    ) -> Result<UpgradeReport, String> {
        let words = |e: core::Error| e.to_string();
        let old = read.old.clone().ok_or_else(|| "The old database can’t be read.".to_owned())?;
        let admin: i64 = body.admin.as_deref().and_then(|a| a.parse().ok()).unwrap_or(-1);
        let name = old.people.iter().find(|p| p.id == admin && p.admin).map(|p| p.name.clone());
        let name = name.unwrap_or_else(|| body.admin_name.trim().to_owned());
        let password = self.core.upgrade_password(text(body.password.clone())).await.map_err(words)?;
        let asked = looked_over(&old, &body);
        let ids = self.core.upgrade_begin(asked.set, asked.add).await.map_err(words)?;
        let done = async {
            self.scan_all(&ids).await?;
            self.upgrading.set(Job::Running {
                step: UpgradeStep::Saving,
                done: count(ids.len()),
                total: count(ids.len()),
            });
            let pictures = self.logo_dir.parent().map_or_else(|| data.join("cache").join("images"), Path::to_owned);
            let libraries: HashMap<i64, i64> = asked.old_ids.iter().copied().zip(ids.iter().copied()).collect();
            let plan = lib::GoPlan {
                libraries,
                folders: asked.folders,
                people: body.people,
                admin: (admin, password),
                admin_name: name.clone(),
                history: body.history && body.people,
                pictures: (data.join("cache").join("images"), ImageCache::new(pictures)),
            };
            self.library.take_go(Arc::clone(&old), plan, asked.last).await.map_err(|e| e.to_string())
        };
        let report = match done.await {
            Ok(report) => report,
            Err(why) => {
                self.take_back(&ids).await;
                return Err(why);
            }
        };
        // The old port, unless it is the one already answered on. It counts from the next start.
        let moved = lib::old_port(&data).filter(|old| *old != port && body.settings);
        let moved = moved.filter(|p| wms_config::save_port_in_data(&data, *p).is_ok());
        Ok(UpgradeReport {
            admin_name: name,
            libraries: count(ids.len()),
            people: count(report.people),
            found: count(report.found),
            not_found: count(report.not_found),
            details: count(report.details),
            pictures_left: count(report.pictures_left),
            watched: count(report.watched),
            positions: count(report.positions),
            ratings: count(report.ratings),
            lists: count(report.lists),
            libraries_left: asked.left,
            limits_changed: report.limits_changed,
            port: moved.map(i32::from),
        })
    }

    /// Scans the libraries that came over, and waits until every one is done.
    async fn scan_all(&self, ids: &[i64]) -> Result<(), String> {
        let scanner = &self.scan.scanner;
        for id in ids {
            scanner.start(*id, lib::ScanMode::Full).await.map_err(|e| e.to_string())?;
        }
        loop {
            let done = ids.iter().filter(|id| !scanner.running(**id)).count();
            self.upgrading.set(Job::Running {
                step: UpgradeStep::Scanning,
                done: count(done),
                total: count(ids.len()),
            });
            if done == ids.len() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// Removes what the first step of a failed import wrote.
    async fn take_back(&self, ids: &[i64]) {
        for id in ids {
            self.scan.scanner.cancel(*id);
        }
        for _ in 0..600 {
            if !ids.iter().any(|id| self.scan.scanner.running(*id)) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if let Err(error) = self.core.upgrade_undo().await {
            // The note stays, so the next start takes it back.
            tracing::error!(%error, "an import that failed couldn't be taken back yet");
        }
        self.scan.rewatch();
    }

    /// The ZIP of the old data, written again for each download.
    async fn pack(&self, data: PathBuf) -> Result<PathBuf, Problem> {
        // Reading makes the copy, also of a database that turns out to be damaged.
        self.upgrading.read(&data).await?;
        let zip = data.join(SCRATCH).join("old-data.zip");
        let to = zip.clone();
        let packed = tokio::task::spawn_blocking(move || lib::pack_old(&data, &data.join(SCRATCH).join("wms.db"), &to));
        packed.await.map_err(|e| Problem::internal(&e))?.map_err(|e| Problem::internal(&e))?;
        Ok(zip)
    }
}

impl UpgradeApi for App {
    async fn get_upgrade(&self, caller: Caller) -> Outcome<Upgrade> {
        let job = self.upgrading.job();
        let waiting = self.core.setup_required().await.map_err(problem)?;
        let data = self.old_data().filter(|_| waiting || !matches!(job, Job::Waiting));
        let mut view = Upgrade {
            found: data.is_some(),
            state: UpgradeState::None,
            old: None,
            step: None,
            done: None,
            total: None,
            report: None,
            error: None,
        };
        let Some((data, _)) = data else { return Ok(view.into()) };
        view.state = match &job {
            Job::Waiting => UpgradeState::Waiting,
            Job::Running { .. } => UpgradeState::Running,
            Job::Done(_) => UpgradeState::Done,
            Job::Failed(_) => UpgradeState::Failed,
        };
        if caller.setup_code.is_none() {
            return Ok(view.into());
        }
        self.proven(&caller)?;
        match job {
            Job::Running { step, done, total } => {
                (view.step, view.done, view.total) = (Some(step), Some(done), Some(total))
            }
            Job::Done(report) => view.report = Some(*report),
            Job::Failed(why) => view.error = Some(why),
            Job::Waiting => {}
        }
        if matches!(view.state, UpgradeState::Waiting | UpgradeState::Failed) {
            let read = self.upgrading.read(&data).await?;
            view.old = read.old.as_deref().map(told);
            view.error = view.error.or_else(|| read.problem.clone());
        }
        Ok(view.into())
    }

    async fn start_upgrade(&self, caller: Caller, body: UpgradeStart) -> Outcome<()> {
        let (data, port) = self.upgrader(&caller).await?;
        let read = self.upgrading.read(&data).await?;
        if read.old.is_none() {
            return Err(Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "unread", "The old data can’t be brought over")
                .detail(read.problem.clone().unwrap_or_default()));
        }
        if !self.upgrading.begin() {
            return Err(Problem::new(StatusCode::CONFLICT, "busy", "It is being brought over already"));
        }
        let app = self.clone();
        tokio::spawn(async move {
            // A task of its own, so that a panic still ends in a failure that is taken back.
            let run = app.clone();
            let scratch = data.join(SCRATCH);
            let work = tokio::spawn(async move { run.bring_over(data, port, read, body).await });
            match work.await {
                Ok(Ok(report)) => {
                    tracing::info!(
                        libraries = report.libraries,
                        people = report.people,
                        "an earlier server's data was brought over"
                    );
                    // The copy holds what the old database did.
                    if let Err(error) = tokio::fs::remove_dir_all(scratch).await {
                        tracing::warn!(%error, "the copy of the old data couldn't be removed");
                    }
                    *app.upgrading.read.lock().await = None;
                    app.upgrading.set(Job::Done(Box::new(report)));
                }
                Ok(Err(why)) => {
                    tracing::warn!("an earlier server's data couldn't be brought over");
                    app.upgrading.set(Job::Failed(why));
                }
                Err(error) => {
                    tracing::error!(%error, "bringing an earlier server's data over stopped");
                    if let Err(error) = app.core.upgrade_undo().await {
                        tracing::error!(%error, "an import that failed couldn't be taken back yet");
                    }
                    app.upgrading.set(Job::Failed("Something went wrong. Nothing was brought over.".into()));
                }
            }
        });
        Ok(().into())
    }

    async fn download_old_data(&self, caller: Caller) -> Outcome<Response> {
        let (data, _) = self.upgrader(&caller).await?;
        let zip = self.pack(data).await?;
        let mut answer = crate::files::send(zip, None, 0).await.map_err(|_| Problem::not_found())?;
        let headers = answer.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment; filename=\"wittymediaserver-old-data.zip\""),
        );
        tracing::info!("the old server's data was downloaded");
        Ok(answer.into())
    }
}
