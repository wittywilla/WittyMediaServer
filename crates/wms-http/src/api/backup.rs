// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Backups: making, keeping, downloading, uploading, checking and restoring them, and bringing back a reset's copy.
//!
//! Who may do what: administrators. While the server has no account, whoever may make the first one (its own computer,
//! or anyone with the setup code) may also bring a backup back, as a backup carries accounts of its own. Whatever can't
//! be undone, or lets a backup out of the server, takes a session confirmed with the password.

use std::{
    io::SeekFrom,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use axum::{
    body::Body,
    extract::{Request, State},
    middleware::Next,
    response::{IntoResponse, Response},
};
use http::{HeaderValue, Method, StatusCode, header};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use witty_client_api::types::*;
use wms_api::{Host, OPERATIONS, Outcome, Problem, server::BackupApi};
use wms_backup as backup;
use wms_core as core;

use super::*;
use crate::{App, Caller};

/// How long a download link lives, as the contract says it.
const LINK_SECONDS: i32 = 600;

fn backup_problem(error: backup::Error) -> Problem {
    use backup::Error as E;
    let words = error.to_string();
    match error {
        E::Failed(_) => Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right").detail(words),
        E::Refused { .. } => {
            Problem::new(StatusCode::BAD_REQUEST, "backup_refused", "This backup can't be used").detail(words)
        }
        E::PasswordNeeded | E::WrongPassword => {
            Problem::new(StatusCode::BAD_REQUEST, "backup_password", "The backup's password is needed").detail(words)
        }
        E::Cancelled => Problem::new(StatusCode::CONFLICT, "stopped", "It was stopped").detail(words),
        other => Problem::internal(&other),
    }
}

fn upload_problem(error: backup::UploadError) -> Problem {
    use backup::UploadError as E;
    let words = error.to_string();
    match error {
        E::NoRoom { .. } => {
            Problem::new(StatusCode::INSUFFICIENT_STORAGE, "no_room", "There isn't room for this file").detail(words)
        }
        E::TooMany => {
            Problem::new(StatusCode::CONFLICT, "too_many_waiting", "Backups are waiting already").detail(words)
        }
        E::Stopped => {
            Problem::new(StatusCode::BAD_REQUEST, "upload_stopped", "The upload stopped part way").detail(words)
        }
        E::Io(e) => Problem::internal(&e),
    }
}

fn busy() -> Problem {
    Problem::new(StatusCode::CONFLICT, "busy", "A backup or restore is already running")
        .detail("Wait for it to finish, or stop it first.")
}

fn percent(step: &backup::Step) -> Option<u8> {
    (step.total > 0).then(|| (u128::from(step.done) * 100 / u128::from(step.total)).min(100) as u8)
}

fn size(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn job(j: backup::Job) -> BackupJob {
    let text = |s: String| (!s.is_empty()).then_some(s);
    BackupJob {
        kind: j.kind.map(|k| match k {
            backup::JobKind::Create => BackupJobKind::Create,
            backup::JobKind::Inspect => BackupJobKind::Inspect,
            backup::JobKind::Restore => BackupJobKind::Restore,
        }),
        running: j.running,
        phase: text(j.phase),
        done: size(j.done),
        total: size(j.total),
        item: text(j.item),
        error: text(j.error),
        needs_password: j.needs_password,
        refused: j.refused,
        file: text(j.file),
        result: text(j.result),
        problems: j.problems,
        restarting: j.restarting,
    }
}

fn schedule(s: backup::schedule::Schedule) -> BackupSchedule {
    use backup::schedule::Frequency as F;
    BackupSchedule {
        frequency: match s.frequency {
            F::Off => BackupFrequency::Off,
            F::Daily => BackupFrequency::Daily,
            F::Weekly => BackupFrequency::Weekly,
        },
        hour: s.hour.into(),
        weekday: s.weekday.into(),
        keep: i32::try_from(s.keep).unwrap_or(i32::MAX),
        parts: s.parts,
        protected: s.protected,
    }
}

fn inspection(i: &backup::Inspection) -> BackupInspection {
    BackupInspection {
        name: i.name.clone(),
        size: size(i.size),
        server_version: i.server_version.clone(),
        created_at: when(i.created),
        protected: i.protected,
        older: i.older,
        parts: i
            .parts
            .iter()
            .map(|p| BackupPartContent {
                id: p.id.clone(),
                label: p.label.clone(),
                description: p.desc.clone(),
                files: size(p.files),
                bytes: size(p.bytes),
                rows: size(p.rows),
                needs: p.needs.clone(),
                has_files: p.has_files,
            })
            .collect(),
        accounts: i
            .accounts
            .iter()
            .map(|a| BackupAccount { name: a.name.clone(), admin: a.admin, kind: a.kind.clone() })
            .collect(),
        libraries: i
            .libraries
            .iter()
            .map(|l| BackupLibrary { name: l.name.clone(), kind: l.kind.clone(), folders: l.folders.clone() })
            .collect(),
        addresses: i.addresses.clone(),
        dropped: i.dropped.clone(),
        hand_edited: i.hand_edited.clone(),
        problems: i.problems.clone(),
        notes: i.notes.clone(),
        needed: size(i.needed),
    }
}

fn path_text(p: &std::path::Path) -> String {
    p.to_string_lossy().into_owned()
}

/// The words a stopped or failed job ends with.
fn unfinished(error: backup::Error) -> core::Unfinished {
    match error {
        backup::Error::Cancelled => core::Unfinished::Cancelled,
        other => core::Unfinished::Failed(other.to_string()),
    }
}

impl App {
    fn backups(&self) -> Result<&backup::Service, Problem> {
        self.backup.as_ref().ok_or_else(|| unavailable("Backups aren't available on this server."))
    }

    /// An administrator, or while there is no account someone allowed to make the first one. `None` is the second.
    async fn admin_or_first_run<'a>(&self, caller: &'a Caller) -> Result<Option<&'a core::Viewer>, Problem> {
        if let Some(viewer) = &caller.viewer {
            return if viewer.is_admin() {
                Ok(Some(viewer))
            } else {
                Err(Problem::new(StatusCode::FORBIDDEN, "admin_only", "Only an administrator can do that"))
            };
        }
        if !self.core.setup_required().await.map_err(problem)? {
            return Err(Problem::signed_out());
        }
        // The same rule as making the first account: its own computer, or the setup code.
        let trusted = caller.origin.here || (self.setup_from_home && caller.origin.home);
        if !trusted {
            let code = caller.setup_code.as_deref().ok_or_else(|| problem(core::Error::SetupCode))?;
            self.core.check_setup_code(code, caller.origin.address).map_err(problem)?;
        }
        Ok(None)
    }

    /// Starts a background job as a task, with the slot already held.
    async fn run_job<F, W>(&self, title: &str, slot: backup::Slot, work: F) -> Result<Task, Problem>
    where
        F: FnOnce(backup::Slot, Arc<dyn Fn(&backup::Step) + Send + Sync>) -> W,
        W: std::future::Future<Output = Result<String, backup::Error>> + Send + 'static,
    {
        let stop = slot.stopper();
        let slot_cell = Arc::new(std::sync::Mutex::new(Some(slot)));
        let take = slot_cell.clone();
        let started = self
            .core
            .start_task("backup", title, move |progress| {
                let observer: Arc<dyn Fn(&backup::Step) + Send + Sync> = {
                    let progress = progress.clone();
                    Arc::new(move |step| {
                        progress.report(percent(step), step.phase.clone());
                        if progress.check().is_err() {
                            stop.store(true, Ordering::Relaxed);
                        }
                    })
                };
                let slot = take.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                let work = slot.map(|slot| work(slot, observer));
                async move {
                    match work {
                        Some(work) => work.await.map_err(unfinished),
                        None => Err(core::Unfinished::Failed("It couldn't start.".into())),
                    }
                }
            })
            .await;
        match started {
            Ok(task) => Ok(super::task(task)),
            Err(error) => {
                // Not started: the slot goes back as if it had never been asked for.
                let slot = slot_cell.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                if let Some(slot) = slot {
                    slot.abandon();
                }
                Err(problem(error))
            }
        }
    }

    /// Asks the server to start again a moment from now, so the answer arrives first.
    fn restart_soon(&self) {
        let network = self.network.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            network.ask_restart();
        });
    }

    async fn view(&self, caller: &Caller, signed_in: bool) -> Result<BackupView, Problem> {
        let service = self.backups()?;
        let v = service.view().await.map_err(backup_problem)?;
        let account = caller.viewer.as_ref().map(|v| &v.account);
        Ok(BackupView {
            parts: v
                .parts
                .iter()
                .map(|p| BackupPart {
                    id: p.id.into(),
                    label: p.label.into(),
                    description: p.desc.into(),
                    default: p.default,
                    needs: p.needs.iter().map(|n| (*n).into()).collect(),
                })
                .collect(),
            files: if signed_in {
                v.files
                    .into_iter()
                    .map(|f| BackupFile {
                        name: f.name,
                        size: size(f.size),
                        created_at: when(f.created),
                        auto: f.auto,
                        protected: f.protected,
                        version: f.version,
                        elsewhere: f.elsewhere,
                    })
                    .collect()
            } else {
                Vec::new()
            },
            folder: signed_in.then(|| path_text(&v.folder)),
            chosen_folder: v.chosen.as_deref().filter(|_| signed_in).map(path_text),
            default_folder: signed_in.then(|| path_text(&v.default_folder)),
            folder_problem: v.folder_problem.filter(|_| signed_in),
            schedule: schedule(v.schedule),
            last_auto: v.last_auto.filter(|_| signed_in).map(when),
            last_error: v.last_error.filter(|_| signed_in),
            job: job(v.job),
            inspection: v.inspection.as_deref().map(inspection),
            pending: v.pending.map(|r| RestoreRequest {
                mode: r.mode,
                parts: r.parts,
                has_database: r.has_db,
                copy: Some(r.copy).filter(|c| !c.is_empty()),
                name: Some(r.name).filter(|c| !c.is_empty()),
                at: when(r.at),
            }),
            last: v.last.map(|r| RestoreResult {
                ok: r.ok,
                mode: r.mode,
                name: Some(r.name).filter(|c| !c.is_empty()),
                parts: r.parts,
                safety: Some(r.safety).filter(|c| !c.is_empty()),
                error: Some(r.error).filter(|c| !c.is_empty()),
                notes: r.notes,
                at: when(r.at),
            }),
            safety: v.safety.into_iter().map(|s| SafetyCopy { name: s.name, at: when(s.at) }).collect(),
            can_restart: true,
            two_factor: account.map(|a| a.two_factor),
            first_run: !signed_in,
        })
    }
}

impl BackupApi for App {
    async fn get_backup(&self, caller: Caller) -> Outcome<BackupView> {
        self.backups()?;
        let viewer = self.admin_or_first_run(&caller).await?;
        Ok(self.view(&caller, viewer.is_some()).await?.into())
    }

    async fn cancel_backup(&self, caller: Caller) -> Outcome<()> {
        let service = self.backups()?;
        self.admin_or_first_run(&caller).await?;
        service.cancel_job();
        Ok(().into())
    }

    async fn create_backup(&self, caller: Caller, body: BackupCreate) -> Outcome<Task> {
        let service = self.backups()?.clone();
        let parts: Vec<String> =
            backup::clean_parts(&body.parts).map_err(backup_problem)?.into_iter().map(Into::into).collect();
        let password = body.password.map(text);
        // Said now, rather than in the job: a chosen folder on a drive that isn't plugged in.
        let folders = service.folders();
        tokio::task::spawn_blocking(move || folders.store_ready()).await.map_err(|e| Problem::internal(&e))?.map_err(
            |e| {
                Problem::new(StatusCode::CONFLICT, "folder_not_ready", "The backup folder isn't ready")
                    .detail(e.to_string())
            },
        )?;
        let slot = service.claim(backup::JobKind::Create).map_err(|_| busy())?;
        tracing::info!(by = caller.viewer()?.account.id, "a backup was asked for");
        let request = backup::CreateRequest { parts, password };
        let task = self
            .run_job("Backing up", slot, move |slot, observer| async move {
                service.create(slot, request, Some(observer)).await
            })
            .await?;
        Ok(task.into())
    }

    async fn download_backup(&self, caller: Caller, query: DownloadBackupQuery) -> Outcome<Response> {
        let service = self.backups()?;
        let found = service.linked(&query.st).map_err(|_| Problem::not_found())?;
        let Some((path, name)) = found else {
            return Err(Problem::signed_out()
                .detail("This download link has run out. Ask for a new one.")
                .fix("Press Download again."));
        };
        Ok(file_answer(path, &name, caller.range.as_deref()).await?.into())
    }

    async fn estimate_backup(&self, _: Caller) -> Outcome<BackupSizes> {
        let sizes = self.backups()?.estimate().await.map_err(backup_problem)?;
        let parts = sizes
            .into_iter()
            .map(|p| BackupPartSize {
                id: p.part.id.into(),
                label: p.part.label.into(),
                description: p.part.desc.into(),
                files: size(p.files),
                bytes: size(p.bytes),
            })
            .collect();
        Ok(BackupSizes { parts }.into())
    }

    async fn delete_backup(&self, caller: Caller, name: String) -> Outcome<()> {
        let service = self.backups()?;
        service.archive_path(&name).map_err(|_| Problem::not_found())?;
        caller.viewer()?.confirmed().map_err(problem)?;
        service.delete(&name).map_err(|_| Problem::not_found())?;
        tracing::info!(%name, by = caller.viewer()?.account.id, "a backup was deleted");
        Ok(().into())
    }

    async fn link_backup(&self, caller: Caller, name: String) -> Outcome<BackupLink> {
        let service = self.backups()?;
        service.archive_path(&name).map_err(|_| Problem::not_found())?;
        caller.viewer()?.confirmed().map_err(problem)?;
        let token = service.link(&name).map_err(|_| Problem::not_found())?;
        tracing::info!(%name, by = caller.viewer()?.account.id, "a backup is being downloaded");
        let url = format!("{}/backup/download?st={token}", witty_client_api::BASE_PATH);
        Ok(BackupLink { url, token, expires_in_seconds: LINK_SECONDS }.into())
    }

    async fn set_backup_folder(&self, caller: Caller, body: BackupFolder) -> Outcome<BackupView> {
        let service = self.backups()?;
        caller.viewer()?.confirmed().map_err(problem)?;
        service.set_folder(&body.folder).await.map_err(|e| match e {
            backup::Error::Failed(_) => {
                Problem::new(StatusCode::BAD_REQUEST, "folder_refused", "That folder can't be used")
                    .detail(e.to_string())
                    .field("/folder")
            }
            other => backup_problem(other),
        })?;
        tracing::info!(folder = %body.folder, by = caller.viewer()?.account.id, "the backup folder changed");
        Ok(self.view(&caller, true).await?.into())
    }

    async fn inspect_backup(&self, caller: Caller, body: BackupInspect) -> Outcome<Task> {
        let service = self.backups()?.clone();
        self.admin_or_first_run(&caller).await?;
        service.archive_path(&body.file).map_err(|_| Problem::not_found())?;
        let slot = service.claim(backup::JobKind::Inspect).map_err(|_| busy())?;
        let (file, password) = (body.file, body.password.map(text));
        let task = self
            .run_job("Checking a backup", slot, move |slot, observer| async move {
                service.inspect(slot, &file, password, Some(observer)).await.map(|()| "The backup checked out.".into())
            })
            .await?;
        Ok(task.into())
    }

    async fn cancel_restore(&self, caller: Caller) -> Outcome<Cancelled> {
        let service = self.backups()?;
        self.admin_or_first_run(&caller).await?;
        // The unpacking makes its folders as it goes: taking the request away now would leave part of a backup behind.
        if service.unpacking() {
            return Err(Problem::new(StatusCode::CONFLICT, "unpacking", "The backup is still being unpacked")
                .detail("Wait for it to finish, then take the restore back."));
        }
        Ok(Cancelled { cancelled: service.take_back_restore().map_err(backup_problem)? }.into())
    }

    async fn start_restore(&self, caller: Caller, body: BackupRestoreStart) -> Outcome<Task> {
        let service = self.backups()?.clone();
        let viewer = self.admin_or_first_run(&caller).await?;
        if body.confirm != "RESTORE" {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "Type RESTORE to confirm")
                .detail("The confirmation must be exactly RESTORE.")
                .field("/confirm"));
        }
        if let Some(viewer) = viewer {
            viewer.confirmed().map_err(problem)?;
        }
        if service.inspection().is_none() {
            return Err(Problem::new(StatusCode::CONFLICT, "not_checked", "Check the backup first"));
        }
        backup::clean_parts(&body.parts).map_err(backup_problem)?;
        let slot = service.claim(backup::JobKind::Restore).map_err(|_| busy())?;
        let by = viewer.map(|v| v.account.id);
        tracing::warn!(parts = %body.parts.join(","), ?by, "a backup is about to be restored");
        let app = self.clone();
        let task = self
            .run_job("Restoring a backup", slot, move |slot, observer| async move {
                service.restore(slot, body.parts, Some(observer)).await?;
                service.restarting();
                app.restart_soon();
                Ok("Ready. The server restarts to bring it in.".into())
            })
            .await?;
        Ok(task.into())
    }

    async fn upload_backup(&self, _: Caller) -> Outcome<Response> {
        // `upload_before_router` answers every one of these before it gets here.
        Err(Problem::internal(&"an upload reached the generated route"))
    }

    async fn set_backup_schedule(&self, caller: Caller, body: BackupScheduleChange) -> Outcome<BackupSchedule> {
        use backup::schedule::{Change, Frequency, Schedule};
        let service = self.backups()?;
        let before = service.schedule();
        let defaults = Schedule::default();
        let new = Schedule {
            frequency: match body.frequency {
                BackupFrequency::Off => Frequency::Off,
                BackupFrequency::Daily => Frequency::Daily,
                BackupFrequency::Weekly => Frequency::Weekly,
                BackupFrequency::Unknown => return Err(Problem::not_found()),
            },
            hour: u8::try_from(body.hour).unwrap_or(u8::MAX),
            weekday: u8::try_from(body.weekday).unwrap_or(u8::MAX),
            keep: u32::try_from(body.keep).unwrap_or(0),
            parts: body.parts.unwrap_or(defaults.parts),
            protected: false,
        };
        // Keeping fewer removes backups at the next run.
        if new.keep < before.keep {
            caller.viewer()?.confirmed().map_err(problem)?;
        }
        let change = Change {
            schedule: new,
            password: body.password.map(text),
            clear_password: body.clear_password.unwrap_or(false),
        };
        let kept = service.save_schedule(change).await.map_err(backup_problem)?;
        tracing::info!(by = caller.viewer()?.account.id, "the backup schedule changed");
        Ok(schedule(kept).into())
    }

    async fn undo_restore(&self, caller: Caller, body: BackupUndo) -> Outcome<Restarting> {
        let service = self.backups()?;
        caller.viewer()?.confirmed().map_err(problem)?;
        service.ask_undo(&body.copy).map_err(|_| Problem::not_found())?;
        tracing::warn!(copy = %body.copy, by = caller.viewer()?.account.id, "a restore is being undone");
        self.restart_soon();
        Ok(Restarting { restarting: true }.into())
    }

    async fn restore_reset_copy(&self, caller: Caller, body: BackupUndo) -> Outcome<Restarting> {
        let service = self.backups()?;
        caller.viewer()?.confirmed().map_err(problem)?;
        let mut request = backup::reset::Request::new(backup::reset::Mode::Restore, Vec::new());
        request.copy = body.copy.clone();
        backup::reset::ask(&service.folders().data, request).map_err(|_| Problem::not_found())?;
        tracing::warn!(copy = %body.copy, by = caller.viewer()?.account.id, "the server was asked to bring back a copy");
        self.restart_soon();
        Ok(Restarting { restarting: true }.into())
    }
}

/// A file as an attachment, in ranges when asked, read in pieces and never held whole.
async fn file_answer(path: std::path::PathBuf, name: &str, range: Option<&str>) -> Result<Response, Problem> {
    let mut file = tokio::fs::File::open(&path).await.map_err(|_| Problem::not_found())?;
    let length = file.metadata().await.map_err(|_| Problem::not_found())?.len();
    let (status, start, end) = match range.map(|r| parse_range(r, length)) {
        None => (StatusCode::OK, 0, length.saturating_sub(1)),
        Some(Some((start, end))) => (StatusCode::PARTIAL_CONTENT, start, end),
        Some(None) => {
            let mut answer =
                Problem::new(StatusCode::RANGE_NOT_SATISFIABLE, "bad_range", "That part of the file isn't there")
                    .into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{length}")) {
                answer.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            return Ok(answer);
        }
    };
    let count = if length == 0 { 0 } else { end - start + 1 };
    file.seek(SeekFrom::Start(start)).await.map_err(|e| Problem::internal(&e))?;
    let stream =
        futures_util::stream::unfold((file.take(count), vec![0u8; 64 << 10]), |(mut file, mut buffer)| async move {
            match file.read(&mut buffer).await {
                Ok(0) | Err(_) => None,
                Ok(n) => Some((Ok::<_, std::io::Error>(bytes::Bytes::copy_from_slice(&buffer[..n])), (file, buffer))),
            }
        });
    let mut answer = (status, Body::from_stream(stream)).into_response();
    let headers = answer.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(count));
    // The name was checked to be letters, digits, dots and dashes.
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, v);
    }
    if status == StatusCode::PARTIAL_CONTENT
        && let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{length}"))
    {
        headers.insert(header::CONTENT_RANGE, v);
    }
    Ok(answer)
}

/// One range of `bytes=a-b`, `bytes=a-` or `bytes=-n`, inside a file of `length`. More than one isn't offered.
fn parse_range(text: &str, length: u64) -> Option<(u64, u64)> {
    let spec = text.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || length == 0 {
        return None;
    }
    let (from, to) = spec.split_once('-')?;
    let (start, end) = match (from.trim(), to.trim()) {
        ("", n) => (length.saturating_sub(n.parse::<u64>().ok().filter(|n| *n > 0)?), length - 1),
        (a, "") => (a.parse().ok()?, length - 1),
        (a, b) => (a.parse().ok()?, b.parse::<u64>().ok()?.min(length - 1)),
    };
    (start <= end && start < length).then_some((start, end))
}

/// Takes a backup's upload before the router does: the generated routes can only hand a handler a JSON body, and this
/// one is a ZIP of any size, which is written to a file as it arrives.
pub(crate) async fn upload_before_router(State(app): State<App>, request: Request, next: Next) -> Response {
    if request.method() != Method::POST || !request.uri().path().ends_with("/backup/restore/upload") {
        return next.run(request).await;
    }
    let (parts, body) = request.into_parts();
    let length = parts.headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    let mut body = wms_api::rt::Upload::of(String::new(), body, length, Duration::from_secs(60));
    match app.upload(&parts, &mut body).await {
        Ok(answer) => answer,
        Err(problem) => {
            // What is left of the body is read first, or the connection is closed after the answer.
            let all = body.drain(wms_api::rt::DRAIN_MOST).await;
            let mut answer = problem.into_response();
            if !all {
                answer.headers_mut().insert(header::CONNECTION, HeaderValue::from_static("close"));
            }
            answer
        }
    }
}

impl App {
    async fn upload(&self, parts: &http::request::Parts, body: &mut wms_api::rt::Upload) -> Result<Response, Problem> {
        let operation =
            OPERATIONS.iter().find(|o| o.id == "uploadBackup").ok_or_else(|| Problem::internal(&"no upload"))?;
        let caller = self.authorize(operation, parts).await?;
        let service = self.backups()?;
        let viewer = self.admin_or_first_run(&caller).await?;
        let length =
            parts.headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
        let mut upload = service.begin_upload(viewer.is_none(), length).map_err(upload_problem)?;
        while let Some(chunk) = body.chunk().await? {
            upload.write(&chunk).await.map_err(upload_problem)?;
        }
        let (file, written) = upload.finish().await.map_err(upload_problem)?;
        let json = serde_json::json!({ "file": file, "size": written });
        let mut answer = (StatusCode::CREATED, json.to_string()).into_response();
        answer.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        answer.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        Ok(answer)
    }

    /// Keeps a backup sent through the backup screen's upload action: an administrator's. The backups folder makes
    /// its own copy of the temporary file, a piece at a time, as an upload kept there; the temporary file goes when
    /// its command is done. Answers the copy's file name, for checking it.
    pub(crate) async fn keep_backup(&self, caller: &Caller, sent: &crate::uploads::Taken) -> Result<String, Problem> {
        use tokio::io::AsyncReadExt;
        if !caller.viewer()?.is_admin() {
            return Err(Problem::forbidden());
        }
        let service = self.backups()?;
        let mut upload = service.begin_upload(false, Some(sent.size)).map_err(upload_problem)?;
        let mut from = tokio::fs::File::open(sent.path()).await.map_err(|e| Problem::internal(&e))?;
        let mut piece = vec![0u8; 64 << 10];
        loop {
            let n = from.read(&mut piece).await.map_err(|e| Problem::internal(&e))?;
            if n == 0 {
                break;
            }
            upload.write(&piece[..n]).await.map_err(upload_problem)?;
        }
        let (file, _) = upload.finish().await.map_err(upload_problem)?;
        Ok(file)
    }
}
