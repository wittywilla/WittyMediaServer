// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! WittyDiagnoser: storage checks of folders chosen by id, disc checks by the installed modules, and their jobs and
//! reports. The rules are in `wms_diag::diagnoser`.

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use jiff::Timestamp;
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::DiagnoserApi};
use wms_diag::{
    diagnoser::{Diagnoser, DiscOptions, LibraryFolders, RETRY_AFTER, Refusal, StorageParts},
    storage::{Finding, Report, Severity, View, report::state},
};

use super::{fs::refused, library_problem, problem, unavailable};
use crate::{App, Caller, folders};

fn failed(why: Refusal) -> Problem {
    let words = why.to_string();
    match why {
        Refusal::NoTargets | Refusal::UnknownTarget => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "Choose the folders again").detail(words).field("/targets")
        }
        Refusal::NotADisc => Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "not_a_disc", "That isn't a disc")
            .detail(words)
            .field("/path"),
        Refusal::NoChecker(_) => {
            Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "no_checker", "Nothing installed checks this disc")
                .detail(words)
                .fix("Install the module that reads this kind of disc in Settings, Modules.")
        }
        Refusal::QueueFull(_) => {
            Problem::new(StatusCode::TOO_MANY_REQUESTS, "queue_full", "Too many checks are waiting")
                .detail(words)
                .retry_after(RETRY_AFTER)
        }
        Refusal::NotFound => Problem::not_found(),
        Refusal::Finished => {
            Problem::new(StatusCode::CONFLICT, "finished", "That check has already finished").detail(words)
        }
    }
}

fn when(ms: u64) -> Option<String> {
    let ms = i64::try_from(ms).ok().filter(|ms| *ms > 0)?;
    Timestamp::from_millisecond(ms).ok().map(|t| t.to_string())
}

fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn severity(s: Severity) -> DiagnoserSeverity {
    match s {
        Severity::Problem => DiagnoserSeverity::Problem,
        Severity::Warn => DiagnoserSeverity::Warn,
        Severity::Info => DiagnoserSeverity::Info,
        Severity::Ok => DiagnoserSeverity::Ok,
    }
}

fn some_text(s: String) -> Option<String> {
    Some(s).filter(|s| !s.is_empty())
}

fn some_list(v: Vec<String>) -> Option<Vec<String>> {
    Some(v).filter(|v| !v.is_empty())
}

fn finding(f: Finding) -> DiagnoserFinding {
    DiagnoserFinding {
        severity: severity(f.severity),
        title: f.title,
        what: some_text(f.what),
        fix: some_text(f.fix),
        details: some_list(f.details),
        names: some_list(f.names),
        more: (f.more > 0).then(|| count(f.more)),
        target: some_text(f.target),
    }
}

fn report(r: Report) -> DiagnoserReport {
    let option = |name: &str| r.options.get(name).copied();
    let options = DiagnoserOptions {
        read_test: option("readTest"),
        write_test: option("writeTest"),
        walk: option("walk"),
        crawl: option("crawl"),
        damage: option("damage"),
    };
    let counts = DiagnoserCounts {
        problem: count(r.count(Severity::Problem)),
        warn: count(r.count(Severity::Warn)),
        info: count(r.count(Severity::Info)),
        ok: count(r.count(Severity::Ok)),
    };
    DiagnoserReport {
        kind: if r.kind == "disc" { DiagnoserKind::Disc } else { DiagnoserKind::Storage },
        state: match r.state.as_str() {
            state::QUEUED => DiagnoserState::Queued,
            state::RUNNING => DiagnoserState::Running,
            state::CANCELLED => DiagnoserState::Cancelled,
            _ => DiagnoserState::Done,
        },
        queued: when(r.queued).unwrap_or_else(|| Timestamp::UNIX_EPOCH.to_string()),
        started: when(r.started),
        finished: when(r.finished),
        worst: r.worst.map(severity),
        dropped: (r.dropped > 0).then(|| count(r.dropped)),
        findings: r.findings.into_iter().map(finding).collect(),
        id: r.id,
        subject: r.subject,
        label: some_text(r.label),
        checked_by: some_text(r.checked_by),
        options,
        version: some_text(r.version),
        counts,
        redacted: r.redacted,
    }
}

fn job(v: View) -> DiagnoserJob {
    DiagnoserJob {
        phase: some_text(v.phase),
        fraction: v.fraction.clamp(0.0, 1.0),
        position: (v.position > 0).then(|| count(v.position)),
        saved: v.saved,
        report: report(v.report),
    }
}

fn no_store<T>(value: T) -> wms_api::Reply<T> {
    wms_api::Reply::from(value).header(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))
}

impl App {
    fn checks(&self) -> Result<&Diagnoser, Problem> {
        self.diagnoser.as_ref().ok_or_else(|| unavailable("WittyDiagnoser isn't available on this server."))
    }

    /// Every library and its folders, as an administrator sees them.
    async fn library_folders(&self, caller: &Caller) -> Result<Vec<LibraryFolders>, Problem> {
        let libraries = self.core.libraries(caller.viewer()?).await.map_err(problem)?;
        Ok(libraries.into_iter().map(|l| LibraryFolders { id: l.id, name: l.name, folders: l.folders }).collect())
    }

    /// Runs a piece of the diagnoser's work that touches the disk off the async threads.
    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(Diagnoser) -> Result<T, Refusal> + Send + 'static,
    ) -> Result<T, Problem> {
        let diagnoser = self.checks()?.clone();
        tokio::task::spawn_blocking(move || work(diagnoser)).await.map_err(|e| Problem::internal(&e))?.map_err(failed)
    }
}

impl DiagnoserApi for App {
    async fn list_diagnoser_targets(&self, caller: Caller) -> Outcome<DiagnoserTargets> {
        let diagnoser = self.checks()?;
        let libraries = self.library_folders(&caller).await?;
        let targets = diagnoser
            .targets(&libraries)
            .into_iter()
            .map(|t| DiagnoserTarget {
                role: match t.role.as_str() {
                    "library" => DiagnoserRole::Library,
                    "transcode" => DiagnoserRole::Transcode,
                    "cache" => DiagnoserRole::Cache,
                    "images" => DiagnoserRole::Images,
                    "logs" => DiagnoserRole::Logs,
                    _ => DiagnoserRole::Data,
                },
                library_id: (t.library_id > 0).then(|| t.library_id.to_string()),
                path: t.path.to_string_lossy().into_owned(),
                name: t.label,
                id: t.id,
            })
            .collect();
        Ok(DiagnoserTargets { targets }.into())
    }

    async fn check_storage(&self, caller: Caller, body: StorageCheck) -> Outcome<DiagnoserJob> {
        self.checks()?;
        let libraries = self.library_folders(&caller).await?;
        let parts = StorageParts {
            read_test: body.read_test.unwrap_or(false),
            write_test: body.write_test.unwrap_or(false),
            walk: body.walk.unwrap_or(false),
        };
        let view = self
            .blocking(move |d| {
                let id = d.check_storage(&body.targets, parts, &libraries)?;
                d.job(&id)
            })
            .await?;
        Ok(job(view).into())
    }

    async fn list_diagnoser_discs(&self, caller: Caller) -> Outcome<DiagnoserDiscs> {
        let checks = self.checks()?.checked_kinds().into_iter().map(str::to_owned).collect();
        let libraries = self.core.libraries(caller.viewer()?).await.map_err(problem)?;
        let names: std::collections::HashMap<i64, String> = libraries.into_iter().map(|l| (l.id, l.name)).collect();
        let discs = self.library.whole_discs().await.map_err(library_problem)?;
        let discs = discs
            .into_iter()
            .filter_map(|d| {
                Some(DiagnoserDisc {
                    item_id: d.id.to_string(),
                    library_id: d.library_id.to_string(),
                    library: names.get(&d.library_id)?.clone(),
                    title: d.title,
                    kind: d.kind.to_owned(),
                    path: d.path,
                })
            })
            .collect();
        Ok(DiagnoserDiscs { discs, checks }.into())
    }

    async fn check_disc(&self, caller: Caller, body: DiscCheck) -> Outcome<DiagnoserJob> {
        self.checks()?;
        let options = DiscOptions { crawl: body.crawl.unwrap_or(false), damage: body.damage.unwrap_or(false) };
        self.admin_path(&caller, &body.path, "/path")?;
        let path = tokio::task::spawn_blocking(move || folders::pick(&body.path))
            .await
            .map_err(|e| Problem::internal(&e))?
            .map_err(refused)?;
        let view = self
            .blocking(move |d| {
                let id = d.check_disc(&path, options)?;
                d.job(&id)
            })
            .await?;
        Ok(job(view).into())
    }

    async fn list_diagnoser_jobs(&self, _: Caller) -> Outcome<DiagnoserJobList> {
        let jobs = self.blocking(|d| Ok(d.jobs())).await?;
        Ok(DiagnoserJobList { jobs: jobs.into_iter().map(job).collect() }.into())
    }

    async fn get_diagnoser_job(&self, _: Caller, job_id: String) -> Outcome<DiagnoserJob> {
        Ok(job(self.blocking(move |d| d.job(&job_id)).await?).into())
    }

    async fn cancel_diagnoser_job(&self, _: Caller, job_id: String) -> Outcome<DiagnoserJob> {
        Ok(job(self.blocking(move |d| d.cancel(&job_id)).await?).into())
    }

    async fn get_diagnoser_report(
        &self,
        _: Caller,
        job_id: String,
        query: GetDiagnoserReportQuery,
    ) -> Outcome<DiagnoserReport> {
        let redact = query.redact.unwrap_or(false);
        let found = self.blocking(move |d| d.report(&job_id, redact)).await?;
        Ok(no_store(report(found)))
    }

    async fn get_diagnoser_report_text(
        &self,
        _: Caller,
        job_id: String,
        query: GetDiagnoserReportTextQuery,
    ) -> Outcome<Response> {
        let redact = query.redact.unwrap_or(false);
        let found = self.blocking(move |d| d.report(&job_id, redact)).await?;
        let mut response = (StatusCode::OK, found.text()).into_response();
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if query.download.unwrap_or(false) {
            // The id is only letters, digits and dashes: the manager made it, and an id that isn't was not found.
            let name = format!("attachment; filename=\"wittydiagnoser-{}.txt\"", found.id);
            if let Ok(value) = HeaderValue::from_str(&name) {
                headers.insert(header::CONTENT_DISPOSITION, value);
            }
        }
        Ok(response.into())
    }
}
