// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The metadata folder (LIB-061, LIB-066): one plain text file per title, written by an export that runs in the
//! background, and read back by a preview and an apply that can be undone as a whole.

use std::sync::{Arc, Mutex};

use http::StatusCode;
use witty_client_api::types as api;
use wms_api::Problem;
use wms_core::Unfinished;
use wms_library as lib;
use wms_scan::metafolder::{export::ExportResult, folder, plan};
use wms_scan::sidecars::{Problem as FileProblem, Severity};

use super::*;
use crate::{App, Caller};

/// The export running, or the last one. One thing at a time: a preview or an apply that read files an export is
/// writing would say what is not so.
#[derive(Default)]
pub(crate) struct Meta {
    job: Mutex<Job>,
    stop: lib::StopFlag,
}

#[derive(Default, Clone)]
struct Job {
    running: bool,
    what: String,
    done: i32,
    total: i32,
    error: Option<String>,
    result: Option<ExportResult>,
}

fn int(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn problem_out(p: FileProblem) -> api::MetaProblem {
    api::MetaProblem {
        file: p.file,
        line: (p.line > 0).then(|| int(p.line)),
        field: (!p.field.is_empty()).then_some(p.field),
        message: p.msg,
        severity: match p.severity {
            Severity::Error => "error".into(),
            Severity::Warning => "warning".into(),
        },
    }
}

fn change_out(c: plan::FileChange) -> api::MetaFileChange {
    api::MetaFileChange {
        file: c.file,
        target: c.target.map(|t| t.as_str().to_owned()),
        id: c.id,
        name: c.name,
        fields: c
            .fields
            .into_iter()
            .map(|f| api::MetaFieldChange { field: f.field, label: f.label, old: f.old, new: f.new, line: int(f.line) })
            .collect(),
    }
}

fn job_out(j: &Job) -> api::MetaJob {
    api::MetaJob {
        running: j.running,
        what: (!j.what.is_empty()).then(|| j.what.clone()),
        done: j.done,
        total: j.total,
        error: j.error.clone(),
        result: j.result.clone().map(|r| api::MetaExported {
            total: int(r.total),
            written: int(r.written),
            kept: int(r.kept),
            unchanged: int(r.unchanged),
            problems: r.problems.into_iter().map(problem_out).collect(),
        }),
    }
}

fn busy() -> Problem {
    Problem::new(StatusCode::CONFLICT, "conflict", "The metadata folder is busy").detail("Try again in a moment.")
}

/// Claims the folder for `what`, or says it is busy.
fn begin(meta: &Meta, what: &str) -> Result<(), Problem> {
    let mut job = meta.job.lock().map_err(|_| busy())?;
    if job.running {
        return Err(busy());
    }
    *job = Job { running: true, what: what.to_owned(), ..Job::default() };
    Ok(())
}

fn end(meta: &Meta) {
    if let Ok(mut job) = meta.job.lock() {
        job.running = false;
        job.what.clear();
    }
}

impl App {
    pub(super) fn meta_folder(&self) -> Result<api::MetaFolder, Problem> {
        let shared = &self.scan.shared;
        let job = shared.meta.job.lock().map_err(|_| busy())?.clone();
        let (mut files, mut pictures) = (0, 0);
        let mut walk_problems = 0;
        if !job.running {
            walk_problems = folder::walk(&shared.meta_dir, |e| {
                if e.kind == "picture" {
                    pictures += 1;
                } else {
                    files += 1;
                }
            })
            .len();
        }
        Ok(api::MetaFolder {
            path: shared.meta_dir.to_string_lossy().into_owned(),
            files,
            pictures,
            walk_problems: int(walk_problems),
            job: job_out(&job),
            layout: [
                "README.txt",
                "Movies/My Film (2001) [item-123].json",
                "Movies/My Film (2001) [item-123]-poster.jpg",
                "Shows/A Show [show-22]/show.json",
                "Shows/A Show [show-22]/S01E01 Pilot [item-311].json",
            ]
            .map(str::to_owned)
            .to_vec(),
        })
    }

    pub(super) async fn meta_export(&self, by: i64, body: api::MetaExportRequest) -> Result<api::MetaJob, Problem> {
        let again = serde_json::to_string(&body).ok();
        let library = body.library.as_deref().map(number).transpose()?;
        let shared = Arc::clone(&self.scan.shared);
        begin(&shared.meta, "export")?;
        let me = self.library.clone();
        let (finish, stop) = (Arc::clone(&shared), shared.meta.stop.clone());
        let started = self
            .core
            .start_task(
                wms_core::TaskSpec {
                    by: Some(by),
                    can_pause: true,
                    again,
                    ..wms_core::TaskSpec::new("metadata", "Writing metadata files")
                },
                move |progress| async move {
                    let export = me.metafolder_export(library, &shared.meta_dir, &stop);
                    tokio::pin!(export);
                    // Asked to stop from the task list: the export stops between files.
                    let res = loop {
                        tokio::select! {
                            r = &mut export => break r,
                            () = tokio::time::sleep(std::time::Duration::from_secs(1)) => {
                                if progress.check().is_err() {
                                    stop.stop();
                                }
                            }
                        }
                    };
                    let cancelled = progress.check().is_err();
                    let outcome = match res {
                        Ok(r) => {
                            let said = format!("{} written, {} unchanged, {} kept", r.written, r.unchanged, r.kept);
                            tracing::info!(
                                written = r.written,
                                unchanged = r.unchanged,
                                kept = r.kept,
                                "metadata folder exported"
                            );
                            if let Ok(mut job) = finish.meta.job.lock() {
                                job.done = int(r.total);
                                job.total = int(r.total);
                                job.result = Some(r);
                            }
                            if cancelled { Err(Unfinished::Cancelled) } else { Ok(said) }
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "the metadata folder couldn't be exported");
                            if let Ok(mut job) = finish.meta.job.lock() {
                                job.error = Some(e.to_string());
                            }
                            Err(Unfinished::Failed(e.to_string()))
                        }
                    };
                    if let Ok(mut job) = finish.meta.job.lock() {
                        job.running = false;
                        job.what.clear();
                    }
                    outcome
                },
            )
            .await;
        if let Err(e) = started {
            end(&self.scan.shared.meta);
            return Err(problem(e));
        }
        let job = self.scan.shared.meta.job.lock().map_err(|_| busy())?.clone();
        Ok(job_out(&job))
    }

    pub(super) async fn meta_preview(&self) -> Result<api::MetaPreview, Problem> {
        let shared = &self.scan.shared;
        begin(&shared.meta, "preview")?;
        let p = self.library.metafolder_preview(&shared.meta_dir).await;
        end(&shared.meta);
        let p = p.map_err(library_problem)?;
        Ok(api::MetaPreview {
            files: int(p.files),
            unchanged: int(p.unchanged),
            changes: p.changes.into_iter().map(change_out).collect(),
            listed: p.listed,
            total: int(p.total),
            problems: p.problems.into_iter().map(problem_out).collect(),
        })
    }

    pub(super) async fn meta_apply(&self, caller: &Caller) -> Result<api::MetaApplied, Problem> {
        let shared = Arc::clone(&self.scan.shared);
        let account = caller.viewer()?.account.id;
        begin(&shared.meta, "apply")?;
        let sources = self.describing().await;
        // It finishes even if the page goes away, so a change is not left half made.
        let me = self.library.clone();
        let done = tokio::spawn(async move {
            let r = match sources {
                Ok(s) => me.metafolder_apply(&shared.meta_dir, &s, Some(account), &shared.meta.stop).await,
                Err(p) => {
                    end(&shared.meta);
                    return Err(p);
                }
            };
            end(&shared.meta);
            r.map_err(library_problem)
        })
        .await
        .map_err(|_| Problem::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", "The apply was cut off"))??;
        let a = done.result;
        Ok(api::MetaApplied {
            applied: int(a.applied),
            fields: int(a.fields),
            skipped: int(a.skipped),
            changes: a.changes.into_iter().map(change_out).collect(),
            problems: a.problems.into_iter().map(problem_out).collect(),
            batch: done.batch,
        })
    }
}
