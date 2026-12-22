// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Running diagnostic checks in the background, one at a time, with a short queue.
//!
//! A job runs on a thread of its own that exists only while there is work: with nothing queued, nothing runs. It
//! reports progress, can be cancelled, and gives way to anyone watching something: while the server is busy it rests
//! for as long as its last piece of work took, so a check never takes more than half of what the disk can do.

use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use super::report::{Finding, Report, Severity, list_reports, load_report, save_report, state};

/// How many jobs may wait.
pub const MAX_WAITING: usize = 8;
/// How many finished jobs stay in memory.
const MAX_RECENT: usize = 8;
/// How many findings one job keeps.
pub const MAX_FINDINGS: usize = 400;

/// Too many checks are waiting.
#[derive(Debug, thiserror::Error)]
#[error("Too many checks are already waiting. Try again when one has finished.")]
pub struct QueueFull;

/// What a check needs from the server.
#[derive(Clone, Default)]
pub struct JobEnv {
    /// Reports go in `<data>/diagnostics`.
    pub data_dir: std::path::PathBuf,
    /// The server version, for reports.
    pub version: String,
    /// Says someone is watching something. `None` means never.
    pub busy: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
}

/// A job as the settings page sees it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct View {
    /// What the job found so far.
    #[serde(flatten)]
    pub report: Report,
    /// Which part is under way.
    #[serde(default)]
    pub phase: String,
    /// How far along, 0 to 1.
    pub fraction: f64,
    /// How many are ahead of a queued job.
    #[serde(default)]
    pub position: usize,
    /// A report can be downloaded.
    pub saved: bool,
}

struct Live {
    report: Report,
    phase: String,
    fraction: f64,
    saved: bool,
}

/// A running job's handle on itself: the check uses it to say what it found and how far it is.
pub struct JobCtx {
    id: String,
    live: Mutex<Live>,
    cancel: AtomicBool,
    scrub: Vec<(String, String)>,
    env: JobEnv,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl JobCtx {
    /// Whether the job was cancelled. A long piece of work looks at this between steps.
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Says which part of the check is under way, and how far along it all is.
    pub fn step(&self, phase: &str, fraction: f64) {
        let mut l = lock(&self.live);
        l.phase = phase.into();
        l.fraction = fraction.clamp(0.0, 1.0);
    }

    /// Moves the bar without changing the words. It never goes backward.
    pub fn progress(&self, fraction: f64) {
        let mut l = lock(&self.live);
        if fraction > l.fraction {
            l.fraction = fraction.min(1.0);
        }
    }

    /// Records what's written on what is being checked.
    pub fn set_label(&self, label: &str) {
        lock(&self.live).report.label = label.into();
    }

    /// Records which module checked what, for a check a module did.
    pub fn set_checker(&self, name: &str) {
        lock(&self.live).report.checked_by = name.into();
    }

    /// Records a finding. Full paths are taken out here, whatever made them.
    pub fn add(&self, mut f: Finding) {
        f.title = self.scrub_text(&f.title);
        f.what = self.scrub_text(&f.what);
        f.fix = self.scrub_text(&f.fix);
        f.details = f.details.iter().map(|d| self.scrub_text(d)).collect();
        let mut l = lock(&self.live);
        if l.report.findings.len() >= MAX_FINDINGS {
            l.report.dropped += 1;
            return;
        }
        *l.report.counts.entry(f.severity).or_insert(0) += 1;
        l.report.worst = Some(match l.report.worst {
            Some(w) if w.rank() <= f.severity.rank() => w,
            _ => f.severity,
        });
        l.report.findings.push(f);
    }

    fn scrub_text(&self, s: &str) -> String {
        let mut s = s.to_string();
        for (path, with) in &self.scrub {
            s = replace_fold(&s, path, with);
            let slashed = path.replace('\\', "/");
            if &slashed != path {
                s = replace_fold(&s, &slashed, with);
            }
        }
        s
    }

    /// Runs a part of a check. A crash there is a result, not a disaster: it's turned into a finding, and the rest of
    /// the check carries on. Answers false after a crash.
    pub fn engine(&self, what: &str, f: impl FnOnce()) -> bool {
        match catch_unwind(AssertUnwindSafe(f)) {
            Ok(()) => true,
            Err(_) => {
                tracing::error!(job = %self.id, step = what, "a diagnostic check crashed");
                self.add(
                    Finding::new(Severity::Problem, "This check crashed")
                        .what(format!("Something went wrong inside the server while {what}. That's a bug in the server, not in your drive."))
                        .fix("Please send this report with a bug report, along with the crash report in Settings, WittyLog."),
                );
                false
            }
        }
    }

    /// Gives way to anyone watching something: when the server is busy, it waits for as long as the last piece of
    /// work took (at most five seconds). Answers false when the job was cancelled.
    pub fn rest(&self, took: Duration) -> bool {
        if self.cancelled() {
            return false;
        }
        let Some(busy) = &self.env.busy else { return true };
        if took.is_zero() || !busy() {
            return true;
        }
        std::thread::sleep(took.min(Duration::from_secs(5)));
        !self.cancelled()
    }

    fn view(&self) -> View {
        let l = lock(&self.live);
        let mut report = l.report.clone();
        report.findings.sort_by_key(|f| f.severity.rank());
        View { report, phase: l.phase.clone(), fraction: l.fraction, position: 0, saved: l.saved }
    }
}

/// `replace_all` that ignores case: a path on Windows comes back in whatever case something chose.
fn replace_fold(s: &str, old: &str, with: &str) -> String {
    if old.is_empty() {
        return s.to_string();
    }
    let (low, low_old) = (s.to_lowercase(), old.to_lowercase());
    if low.len() != s.len() || low_old.len() != old.len() {
        return s.replace(old, with); // lower-casing changed the bytes: exact only
    }
    let mut out = String::new();
    let (mut rest, mut low_rest) = (s, low.as_str());
    while let Some(i) = low_rest.find(&low_old) {
        out.push_str(&rest[..i]);
        out.push_str(with);
        rest = &rest[i + old.len()..];
        low_rest = &low_rest[i + old.len()..];
    }
    out.push_str(rest);
    out
}

type Work = Box<dyn FnOnce(&JobCtx) + Send>;

struct Queued {
    ctx: Arc<JobCtx>,
    work: Work,
}

struct Inner {
    env: JobEnv,
    state: Mutex<Queue>,
    idle: Condvar,
    ids: AtomicU64,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Queued>,
    running: Option<Arc<JobCtx>>,
    recent: VecDeque<Arc<JobCtx>>,
    working: bool,
}

/// Runs the checks, one at a time.
#[derive(Clone)]
pub struct Manager {
    inner: Arc<Inner>,
}

impl Manager {
    /// A manager. It starts nothing until a job arrives.
    pub fn new(env: JobEnv) -> Manager {
        Manager {
            inner: Arc::new(Inner {
                env,
                state: Mutex::new(Queue::default()),
                idle: Condvar::new(),
                ids: AtomicU64::new(0),
            }),
        }
    }

    /// Queues a job. `scrub` lists full paths that must never reach a finding, and what to say instead.
    pub fn submit(
        &self,
        kind: &str,
        subject: &str,
        options: std::collections::BTreeMap<String, bool>,
        scrub: Vec<(String, String)>,
        work: impl FnOnce(&JobCtx) + Send + 'static,
    ) -> Result<String, QueueFull> {
        let mut q = lock(&self.inner.state);
        if q.waiting.len() >= MAX_WAITING {
            return Err(QueueFull);
        }
        let n = self.inner.ids.fetch_add(1, Ordering::Relaxed);
        let id = format!("diag-{:x}-{n}", now_ms());
        let report = Report {
            id: id.clone(),
            kind: kind.into(),
            state: state::QUEUED.into(),
            subject: subject.into(),
            options,
            version: self.inner.env.version.clone(),
            queued: now_ms(),
            ..Report::default()
        };
        let ctx = Arc::new(JobCtx {
            id: id.clone(),
            live: Mutex::new(Live { report, phase: String::new(), fraction: 0.0, saved: false }),
            cancel: AtomicBool::new(false),
            scrub,
            env: self.inner.env.clone(),
        });
        q.waiting.push_back(Queued { ctx, work: Box::new(work) });
        if !q.working {
            q.working = true;
            let me = self.clone();
            if std::thread::Builder::new().name("wittydiagnoser".into()).spawn(move || me.worker()).is_err() {
                q.working = false;
                q.waiting.pop_back();
                return Err(QueueFull);
            }
        }
        Ok(id)
    }

    fn worker(&self) {
        loop {
            let job = {
                let mut q = lock(&self.inner.state);
                match q.waiting.pop_front() {
                    None => {
                        q.working = false;
                        self.inner.idle.notify_all();
                        return;
                    }
                    Some(j) => {
                        q.running = Some(Arc::clone(&j.ctx));
                        j
                    }
                }
            };
            self.run_job(&job.ctx, job.work);
            let mut q = lock(&self.inner.state);
            q.running = None;
            q.recent.push_back(Arc::clone(&job.ctx));
            while q.recent.len() > MAX_RECENT {
                q.recent.pop_front();
            }
        }
    }

    fn run_job(&self, ctx: &Arc<JobCtx>, work: Work) {
        {
            let mut l = lock(&ctx.live);
            l.report.state = state::RUNNING.into();
            l.report.started = now_ms();
        }
        tracing::info!(job = %ctx.id, "a diagnostic check started");
        ctx.engine("running this check", || work(ctx));
        let final_state = if ctx.cancelled() { state::CANCELLED } else { state::DONE };
        let finished = now_ms();
        let snapshot = {
            let mut l = lock(&ctx.live);
            l.report.state = final_state.into();
            l.report.finished = finished;
            l.report.findings.sort_by_key(|f| f.severity.rank());
            l.report.clone()
        };
        // Saved before it's called saved: whoever sees it finished can download the report at once.
        let saved = match save_report(&self.inner.env.data_dir, &snapshot) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(job = %ctx.id, error = %e, "could not save a diagnostic report");
                false
            }
        };
        let mut l = lock(&ctx.live);
        l.phase.clear();
        if final_state == state::DONE {
            l.fraction = 1.0;
        }
        l.saved = saved;
        tracing::info!(job = %ctx.id, state = final_state, "a diagnostic check finished");
    }

    /// Stops a job. Answers false when there's no such job.
    pub fn cancel(&self, id: &str) -> bool {
        let mut q = lock(&self.inner.state);
        if let Some(i) = q.waiting.iter().position(|j| j.ctx.id == id) {
            let Some(job) = q.waiting.remove(i) else { return false };
            {
                let mut l = lock(&job.ctx.live);
                l.report.state = state::CANCELLED.into();
                l.report.finished = now_ms();
            }
            job.ctx.cancel.store(true, Ordering::Relaxed);
            q.recent.push_back(job.ctx);
            return true;
        }
        if let Some(j) = q.running.as_ref().filter(|j| j.id == id) {
            j.cancel.store(true, Ordering::Relaxed);
            return true;
        }
        q.recent.iter().any(|j| j.id == id)
    }

    fn find(q: &Queue, id: &str) -> Option<Arc<JobCtx>> {
        q.running.iter().chain(q.waiting.iter().map(|j| &j.ctx)).chain(q.recent.iter()).find(|j| j.id == id).cloned()
    }

    /// A job by id, from memory or from its saved report.
    pub fn job_view(&self, id: &str) -> Option<View> {
        let (found, position) = {
            let q = lock(&self.inner.state);
            let position =
                q.waiting.iter().position(|w| w.ctx.id == id).map_or(0, |i| i + 1 + usize::from(q.running.is_some()));
            (Self::find(&q, id), position)
        };
        if let Some(j) = found {
            let mut v = j.view();
            v.position = position;
            return Some(v);
        }
        load_report(&self.inner.env.data_dir, id).map(|r| View {
            report: r,
            phase: String::new(),
            fraction: 1.0,
            position: 0,
            saved: true,
        })
    }

    /// A finished job's report by id; one still running gives what it has so far.
    pub fn report_for(&self, id: &str) -> Option<Report> {
        self.job_view(id).map(|v| v.report)
    }

    /// What's running and waiting, then the saved reports, newest first, without their findings.
    pub fn jobs(&self) -> Vec<View> {
        let live: Vec<(Arc<JobCtx>, usize)> = {
            let q = lock(&self.inner.state);
            let first = usize::from(q.running.is_some());
            let mut out: Vec<(Arc<JobCtx>, usize)> = q.running.iter().map(|j| (Arc::clone(j), 0)).collect();
            out.extend(q.waiting.iter().enumerate().map(|(i, j)| (Arc::clone(&j.ctx), i + 1 + first)));
            // Saved ones are read back below. One cancelled while it waited has no report, and is listed from memory.
            out.extend(q.recent.iter().rev().filter(|j| !lock(&j.live).saved).map(|j| (Arc::clone(j), 0)));
            out
        };
        let mut out: Vec<View> = live
            .into_iter()
            .map(|(j, position)| {
                let mut v = j.view();
                v.position = position;
                v.report.findings.clear();
                v
            })
            .collect();
        for r in list_reports(&self.inner.env.data_dir) {
            // A job just finishing can be running and saved for a moment.
            if !out.iter().any(|v| v.report.id == r.id) {
                out.push(View { report: r, phase: String::new(), fraction: 1.0, position: 0, saved: true });
            }
        }
        out
    }

    /// Waits until nothing is running or waiting. For tests and for shutting down.
    pub fn wait_idle(&self, limit: Duration) -> bool {
        let q = lock(&self.inner.state);
        let (q, _) =
            self.inner.idle.wait_timeout_while(q, limit, |q| q.working).unwrap_or_else(PoisonError::into_inner);
        !q.working
    }
}
