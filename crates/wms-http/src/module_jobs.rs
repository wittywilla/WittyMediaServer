// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Runs what modules ask the server to do for them, when it's due or when an administrator says so. Each run is a task
//! like the server's own work: it shows in the task list, says how far it is, and can be stopped.

use std::{future::pending, sync::Arc, time::Duration};

use jiff::{Timestamp, tz::TimeZone};
use tokio::sync::Semaphore;
use wms_core::{Core, Error, Task, Unfinished};
use wms_modules::{JobRunWhy, ModuleJob, Modules};

/// How many jobs that came due run at a time, so that a small computer isn't swamped after it starts.
const AT_ONCE: usize = 2;

/// How soon a job that couldn't start is tried again.
const AGAIN: Duration = Duration::from_secs(60);

/// The longest the runner sleeps with something to wait for: the computer's clock may have been changed meanwhile.
const LONGEST: Duration = Duration::from_secs(60 * 60);

/// The kind of a job's tasks.
pub(crate) fn kind(job: &ModuleJob) -> String {
    format!("module.{}.{}", job.module, job.id)
}

/// When a job last began.
pub(crate) async fn last(core: &Core, job: &ModuleJob) -> Result<Option<Timestamp>, Error> {
    Ok(core.last_began(kind(job)).await?.and_then(|at| Timestamp::from_second(at).ok()))
}

/// Starts a job, unless it's running already. `held` is let go when it ends.
pub(crate) async fn start<H: Send + 'static>(
    core: &Core,
    modules: &Modules,
    job: &ModuleJob,
    why: JobRunWhy,
    held: H,
) -> Result<Task, Error> {
    let (modules, module, id) = (modules.clone(), job.module.clone(), job.id.clone());
    let title = format!("{}: {}", job.module_name, job.label);
    core.start_task(wms_core::TaskSpec::new(kind(job), title), move |progress| async move {
        let _held = held;
        let told = progress.clone();
        let report = move |share: Option<f64>, detail: Option<String>| {
            let percent = share.map(|share| (share * 100.0).clamp(0.0, 100.0) as u8);
            told.report(percent, detail.unwrap_or_default());
        };
        tokio::select! {
            answer = modules.run_job(&module, &id, why, report) => match answer {
                Ok(done) => Ok(done.note.filter(|note| !note.is_empty()).unwrap_or_else(|| "Done.".into())),
                Err(problem) => {
                    let why = if problem.detail.is_empty() { problem.title } else { problem.detail };
                    Err(match problem.fix.is_empty() {
                        true => Unfinished::Failed(why),
                        false => Unfinished::Advised { why, fix: problem.fix.to_string() },
                    })
                }
            },
            () = progress.stopped() => Err(Unfinished::Cancelled),
        }
    })
    .await
}

/// Runs every module's jobs as they come due, for as long as it's awaited. It sleeps until the next one, and wakes when
/// a module is turned on or off.
pub async fn run(core: Core, modules: Modules) {
    let mut turned = modules.turned();
    let room = Arc::new(Semaphore::new(AT_ONCE));
    loop {
        turned.borrow_and_update();
        let (now, zone) = (Timestamp::now(), TimeZone::system());
        let (mut next, mut full) = (None::<Duration>, false);
        let mut sooner = |wait: Duration| next = Some(next.map_or(wait, |next| next.min(wait)));
        for job in modules.jobs() {
            let last = match last(&core, &job).await {
                Ok(last) => last,
                Err(error) => {
                    tracing::warn!(module = job.module, job = job.id, %error, "when a job last ran couldn't be read");
                    sooner(AGAIN);
                    continue;
                }
            };
            let Some(due) = job.due(last, &zone) else { continue };
            if due > now {
                sooner(Duration::try_from(due.duration_since(now)).unwrap_or(AGAIN));
                continue;
            }
            // Others are running: this one waits for one of them to end.
            let Ok(place) = room.clone().try_acquire_owned() else {
                full = true;
                continue;
            };
            let first = job.at_start && last.is_none_or(|last| last < job.since);
            let why = if first { JobRunWhy::Start } else { JobRunWhy::Schedule };
            if let Err(error) = start(&core, &modules, &job, why, place).await {
                tracing::debug!(module = job.module, job = job.id, %error, "a job that is due didn't start");
            }
            // It says when it's due again once it has begun, and one that couldn't start is tried again.
            sooner(AGAIN);
        }
        let sleep = async {
            match next {
                Some(wait) => tokio::time::sleep(wait.min(LONGEST)).await,
                None => pending().await,
            }
        };
        let vacant = async {
            if full {
                drop(room.acquire().await);
            } else {
                pending().await
            }
        };
        tokio::select! {
            () = sleep => {}
            () = vacant => {}
            heard = turned.changed() => if heard.is_err() { return },
        }
    }
}
