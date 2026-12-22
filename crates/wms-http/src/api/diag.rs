// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Logs, crash reports, the system screen and the statistics. The rules are in `wms_diag::service`.

use std::{collections::BTreeMap, convert::Infallible};

use axum::{
    body::Body,
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use futures_util::{StreamExt as _, stream};
use http::{HeaderName, HeaderValue, StatusCode, header};
use serde::{Serialize, de::DeserializeOwned};
use witty_client_api::types::*;
use wms_api::{
    Outcome, Problem,
    server::{LogsApi, SystemApi},
};
use wms_diag::service::{self as diag, Diag};

use super::{problem, unavailable};
use crate::{App, Caller, watching};

/// The parts of the statistics an account may see without the whole machine.
const OWN: [&str; 3] = ["server", "streams", "libraries"];
/// How long the libraries' figures are kept.
const FIGURES_KEEP: std::time::Duration = std::time::Duration::from_secs(60);
/// The libraries' figures by account, and when they were added up.
pub(crate) type KeptFigures =
    std::collections::HashMap<i64, (std::time::Instant, std::sync::Arc<wms_library::Figures>)>;

fn whole(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// What the service says went wrong, as the contract says it.
fn failed(error: diag::Error) -> Problem {
    let words = error.to_string();
    match error {
        diag::Error::Invalid { field, .. } => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right").detail(words).field(field)
        }
        diag::Error::NotFound => Problem::not_found(),
        diag::Error::Busy => Problem::new(StatusCode::TOO_MANY_REQUESTS, "busy", "Another search is running")
            .detail(words)
            .retry_after(std::time::Duration::from_secs(5)),
        diag::Error::TooSoon(_) => {
            Problem::new(StatusCode::TOO_MANY_REQUESTS, "too_soon", "That was done a moment ago")
                .detail(words)
                .retry_after(std::time::Duration::from_secs(10))
        }
        diag::Error::Limited(_) => Problem::new(StatusCode::TOO_MANY_REQUESTS, "too_many", "Too many")
            .detail(words)
            .retry_after(std::time::Duration::from_secs(60)),
        diag::Error::Db(_) | diag::Error::System(_) => Problem::internal(&words),
    }
}

/// The same words on both sides: a view of the service as the contract's type.
fn same<T: Serialize, U: DeserializeOwned>(view: &T) -> Result<U, Problem> {
    let value = serde_json::to_value(view).map_err(|e| Problem::internal(&e))?;
    serde_json::from_value(value).map_err(|e| Problem::internal(&e))
}

fn text(body: String, extra: &[(HeaderName, String)]) -> Response {
    let mut response = (StatusCode::OK, body).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    for (name, value) in extra {
        if let Ok(value) = HeaderValue::from_str(value) {
            headers.insert(name.clone(), value);
        }
    }
    response
}

fn attachment(name: &str) -> (HeaderName, String) {
    (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\""))
}

/// Whether a request asks for a yes: anything but a plain no.
fn flag(v: Option<bool>) -> bool {
    v.unwrap_or(false)
}

impl App {
    fn service(&self, what: &str) -> Result<&Diag, Problem> {
        self.diag.as_ref().ok_or_else(|| unavailable(what))
    }

    fn logs(&self) -> Result<&Diag, Problem> {
        self.service("Logs aren't available on this server.")
    }

    fn system(&self) -> Result<&Diag, Problem> {
        self.service("The system screen and statistics aren't available on this server.")
    }

    /// The installed modules, for the log settings; `None` when modules aren't running or can't be listed.
    async fn installed_for_logs(&self) -> Option<Vec<diag::InstalledModule>> {
        let list = self.modules.as_ref()?.list().await.ok()?;
        Some(list.into_iter().map(|m| diag::InstalledModule { id: m.id, name: m.name, version: m.version }).collect())
    }

    /// What this account may see of the statistics: whether any, and whether the whole machine.
    async fn metrics_access(&self, caller: &Caller) -> Result<(bool, bool), Problem> {
        let viewer = caller.viewer()?;
        if viewer.is_admin() {
            return Ok((true, true));
        }
        let visible = match self.system()?.stats_viewers().await.as_str() {
            "everyone" => true,
            "adults" => viewer.account.role.is_adult(),
            _ => false,
        };
        Ok((visible, false))
    }

    async fn metrics_visible(&self, caller: &Caller) -> Result<bool, Problem> {
        let (visible, full) = self.metrics_access(caller).await?;
        if visible {
            Ok(full)
        } else {
            Err(Problem::new(StatusCode::FORBIDDEN, "stats_hidden", "Statistics aren't available to this account")
                .detail("The owner has chosen who may see statistics, and this account isn't one of them."))
        }
    }

    async fn metrics_now(&self, caller: &Caller, full: bool, sections: &Option<String>) -> Result<MetricsNow, Problem> {
        let diag = self.system()?;
        let asked: Vec<&str> = sections.as_deref().unwrap_or_default().split(',').filter(|s| !s.is_empty()).collect();
        let want = |id: &str| (full || OWN.contains(&id)) && (asked.is_empty() || asked.contains(&id));
        let sample = if full
            && ["cpu", "temperature", "memory", "disks", "diskio", "network", "process"].iter().any(|s| want(s))
        {
            Some(diag.reading().await)
        } else {
            None
        };
        let now = jiff::Timestamp::now().as_second();
        let mut out = serde_json::json!({ "time": sample.as_ref().map_or(now, |s| s.time.max(now)) });
        if let Some(map) = out.as_object_mut() {
            let mut put = |k: &str, v: serde_json::Value| {
                map.insert(k.into(), v);
            };
            if want("server") {
                let name = if full { self.core.settings().await.map_err(problem)?.server_name } else { String::new() };
                put(
                    "server",
                    serde_json::json!({
                        "name": (!name.is_empty()).then_some(name),
                        "version": env!("CARGO_PKG_VERSION"),
                        "os": std::env::consts::OS,
                        "arch": std::env::consts::ARCH,
                        "uptimeSec": diag.uptime_secs(),
                    }),
                );
            }
            if let Some(s) = sample {
                let mut keep = |on: bool, k: &str, v: serde_json::Value| {
                    if on && !v.is_null() {
                        put(k, v);
                    }
                };
                let json = |v: &dyn erased::Json| v.value();
                keep(want("cpu") || want("temperature"), "cpu", json(&s.cpu));
                keep(want("memory"), "memory", json(&s.memory));
                keep(want("disks") || want("diskio"), "disks", json(&s.disks));
                keep(want("disks") || want("diskio"), "volumes", json(&s.volumes));
                keep(want("network"), "net", json(&s.net));
                keep(want("process"), "process", json(&s.process));
            }
            if want("gpu") {
                let gpus = diag.gpus().await;
                if !gpus.is_empty() {
                    map.insert("gpu".into(), serde_json::to_value(gpus).map_err(|e| Problem::internal(&e))?);
                }
            }
        }
        let mut out: MetricsNow = serde_json::from_value(out).map_err(|e| Problem::internal(&e))?;
        if want("streams") {
            let (streams, transcodes) = self.streams_now(caller.viewer()?, full).await?;
            (out.streams, out.transcodes) = (Some(streams), transcodes);
        }
        if want("modules")
            && let Some(modules) = &self.modules
        {
            let list = modules.list().await.map_err(|e| Problem::internal(&e))?;
            let view = |m: wms_modules::Installed| ModuleNow {
                id: m.id,
                name: m.name,
                version: m.version,
                enabled: m.enabled,
                trouble: m.state.map(|(_, why)| why).filter(|why| !why.is_empty()),
            };
            out.modules = Some(list.into_iter().map(view).collect());
        }
        Ok(out)
    }

    /// Who is watching what: everyone for the whole machine's view, and otherwise the account's own.
    async fn streams_now(
        &self,
        viewer: &wms_core::Viewer,
        full: bool,
    ) -> Result<(Vec<StreamNow>, Option<TranscodesNow>), Problem> {
        let me = viewer.account.id;
        let list = self.playbacks.watching.now();
        let names = self.account_names(viewer, full && !list.is_empty()).await?;
        let streams = list
            .iter()
            .filter(|s| full || s.account == me)
            .map(|s| {
                let shown = s.shown();
                StreamNow {
                    id: s.id.clone(),
                    account_id: s.account.to_string(),
                    account: names.get(&s.account).cloned().unwrap_or_default(),
                    device: Some(shown.device).filter(|d| !d.is_empty()),
                    home: shown.home,
                    item_id: s.item.map(|i| i.to_string()),
                    title: shown.title,
                    method: match shown.method {
                        watching::DIRECT => StreamMethod::Direct,
                        watching::REMUX => StreamMethod::Remux,
                        watching::LIVE => StreamMethod::Live,
                        _ => StreamMethod::Transcode,
                    },
                    reasons: shown.reasons,
                    width: shown.width.and_then(|n| i32::try_from(n).ok()),
                    height: shown.height.and_then(|n| i32::try_from(n).ok()),
                    file_kbps: shown.file_kbps.map(whole),
                    sending_kbps: whole(s.sending_kbps()),
                    bytes: whole(s.bytes()),
                    started_at: s.started_at,
                }
            })
            .collect();
        let transcodes = self.engine.get().filter(|_| full).map(|e| TranscodesNow {
            active: i32::try_from(e.sessions.active_count()).unwrap_or(i32::MAX),
            max: i32::try_from(e.sessions.config().max_transcodes).unwrap_or(i32::MAX),
        });
        Ok((streams, transcodes))
    }

    /// The names of the accounts: everyone's, or only the caller's own.
    async fn account_names(&self, viewer: &wms_core::Viewer, all: bool) -> Result<BTreeMap<i64, String>, Problem> {
        let mut names = BTreeMap::from([(viewer.account.id, viewer.account.name.clone())]);
        if all {
            names.extend(self.core.accounts(viewer).await.map_err(problem)?.into_iter().map(|a| (a.id, a.name)));
        }
        Ok(names)
    }

    /// The libraries' figures for an account, kept for a minute.
    async fn figures(
        &self,
        viewer: &wms_core::Viewer,
        fresh: bool,
    ) -> Result<std::sync::Arc<wms_library::Figures>, Problem> {
        let kept = || self.figures.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !fresh
            && let Some((at, figures)) = kept().get(&viewer.account.id)
            && at.elapsed() < FIGURES_KEEP
        {
            return Ok(figures.clone());
        }
        let made = std::sync::Arc::new(self.library.figures(viewer).await.map_err(super::library_problem)?);
        let mut kept = kept();
        kept.retain(|_, (at, _)| at.elapsed() < FIGURES_KEEP);
        kept.insert(viewer.account.id, (std::time::Instant::now(), made.clone()));
        Ok(made)
    }

    /// The report without the server's upkeep: what there is, and what was watched.
    async fn report(&self, viewer: &wms_core::Viewer, full: bool, fresh: bool) -> Result<MetricsReport, Problem> {
        let figures = self.figures(viewer, fresh).await?;
        let libraries = self.core.libraries(viewer).await.map_err(problem)?;
        let amounts = |list: &[wms_library::Amount]| {
            list.iter().map(|a| ReportAmount { name: a.name.clone(), items: a.items, bytes: a.bytes }).collect()
        };
        let watched = wms_library::WatchQuery {
            account: (!full).then_some(viewer.account.id),
            from_day: 0,
            library: None,
            by: wms_library::WatchBy::Title,
            limit: 20,
        };
        let watched = self.library.most_watched(viewer, watched).await.map_err(super::library_problem)?;
        let mut report = MetricsReport {
            generated_at: jiff::Timestamp::now().as_second(),
            libraries: libraries
                .iter()
                .map(|l| {
                    let size = figures.libraries.iter().find(|f| f.id == l.id).cloned().unwrap_or_default();
                    ReportLibrary {
                        id: l.id.to_string(),
                        name: l.name.clone(),
                        kind: l.kind.word().to_owned(),
                        items: size.items,
                        bytes: size.bytes,
                        missing: size.missing,
                        last_scan_at: size.last_scan_at,
                    }
                })
                .collect(),
            kinds: amounts(&figures.kinds),
            codecs: amounts(&figures.codecs),
            resolutions: amounts(&figures.resolutions),
            most_watched: watched
                .into_iter()
                .map(|w| ReportWatched {
                    item_id: w.id.to_string(),
                    title: w.name,
                    seconds: w.seconds.round() as i64,
                    people: w.people,
                })
                .collect(),
            duplicates: None,
            savings: None,
            sent: None,
            peak: None,
            database: None,
            caches: None,
            logs: None,
            scans: None,
        };
        if full {
            let diag = self.system()?;
            let twice = self.library.duplicates(viewer).await.map_err(super::library_problem)?;
            report.duplicates = Some(ReportDuplicates {
                groups: twice.groups,
                wasted_bytes: twice.wasted_bytes,
                top: twice
                    .top
                    .into_iter()
                    .map(|d| ReportDuplicate {
                        title: d.title,
                        year: d.year.and_then(|y| i32::try_from(y).ok()),
                        copies: d.copies,
                        bytes: d.bytes,
                        wasted_bytes: d.wasted,
                    })
                    .collect(),
            });
            report.savings = Some(ReportSavings {
                items: figures.older.items,
                bytes: figures.older.bytes,
                // Newer formats manage about the same picture in 40% less.
                estimated_bytes: figures.older.bytes / 5 * 2,
            });
            self.playbacks.watching.save().await;
            let names = self.account_names(viewer, true).await?;
            report.sent = Some(
                diag.sent()
                    .await
                    .map_err(failed)?
                    .into_iter()
                    .map(|s| ReportSent {
                        account_id: s.account.to_string(),
                        account: names.get(&s.account).cloned().unwrap_or_default(),
                        bytes: whole(s.bytes),
                    })
                    .collect(),
            );
            let peak = diag.peak().await.map_err(failed)?;
            report.peak = peak.map(|p| ReportPeak { streams: i32::try_from(p.streams).unwrap_or(i32::MAX), at: p.at });
            let upkeep = diag.upkeep(fresh).await;
            report.database = Some(same(&upkeep.database)?);
            report.caches = Some(same(&upkeep.caches)?);
            report.logs = Some(same(&upkeep.logs)?);
            let scans = wms_core::TaskQuery { kind: Some("scan".into()), limit: Some(30), ..Default::default() };
            // The owner may have turned the list of tasks off.
            let scans = self.core.task_history(viewer, scans).await.map(|(scans, _)| scans).unwrap_or_default();
            let scan = |t: wms_core::Task| ReportScan {
                library: t.library.map(|(_, name)| name).unwrap_or_default(),
                state: t.state.word().to_owned(),
                files: t.done.unwrap_or(0),
                seconds: t.ended_at.map_or(0, |end| (end - t.started_at).max(0)),
                ended_at: t.ended_at.unwrap_or(t.started_at),
            };
            report.scans = Some(scans.into_iter().map(scan).collect());
        }
        Ok(report)
    }
}

mod erased {
    /// Something that can be written as JSON.
    pub trait Json {
        fn value(&self) -> serde_json::Value;
    }
    impl<T: serde::Serialize> Json for T {
        fn value(&self) -> serde_json::Value {
            serde_json::to_value(self).unwrap_or_default()
        }
    }
}

fn event_stream(body: impl futures_util::Stream<Item = Result<Bytes, Infallible>> + Send + 'static) -> Response {
    let headers = [
        (header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream")),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        // Asks nginx not to hold events back until it has a bufferful.
        (HeaderName::from_static("x-accel-buffering"), HeaderValue::from_static("no")),
    ];
    (headers, Body::from_stream(body)).into_response()
}

/// Opens a folder in the computer's file manager, on its own screen.
fn open_folder(dir: &std::path::Path) -> std::io::Result<()> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(program)
        .arg(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    // Waited for apart, so it doesn't stay in the process list.
    std::thread::spawn(move || child.wait());
    Ok(())
}

impl App {
    /// What Repair found and how the modules are, for a support bundle. Without Repair the bundle has none of it.
    async fn bundle_files(&self) -> Vec<wms_log::bundle::BundleFile> {
        let Some(service) = self.repair.clone() else { return Vec::new() };
        tokio::task::spawn_blocking(move || service.bundle_files()).await.unwrap_or_default()
    }

    /// How things are logged now, with every module that is on and what it can log in more detail.
    pub(super) async fn log_settings(&self, caller: &Caller) -> Result<LogSettings, Problem> {
        let installed = self.installed_for_logs().await;
        let view = self.logs()?.logs(caller.origin.here, installed.as_deref()).await.map_err(failed)?;
        let mut settings: LogSettings = same(&view)?;
        // What each module says it can log in more detail comes after what the server offers for all of them.
        for m in self.modules.iter().flat_map(wms_modules::Modules::log_topics) {
            let known = settings.modules.iter().position(|l| l.id.eq_ignore_ascii_case(&m.module));
            let at = known.unwrap_or_else(|| {
                settings.modules.push(LogModule {
                    id: m.module,
                    name: m.name.clone(),
                    version: String::new(),
                    new: false,
                    missing: false,
                    level: None,
                    topics: Vec::new(),
                    offers: Vec::new(),
                    lines: 0,
                    warnings: 0,
                    errors: 0,
                });
                settings.modules.len() - 1
            });
            if let Some(l) = settings.modules.get_mut(at) {
                l.name = m.name;
                for t in m.topics {
                    if l.offers.iter().all(|o| o.id != t.id) {
                        l.offers.push(LogTopic { id: t.id, label: t.label, description: t.description });
                    }
                }
            }
        }
        settings.modules.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(settings)
    }

    async fn known(&self, caller: &Caller) -> diag::Known {
        let mut known = diag::Known::default();
        let Ok(viewer) = caller.viewer() else { return known };
        if let Ok(accounts) = self.core.accounts(viewer).await {
            known.users = accounts.into_iter().map(|a| a.name).collect();
        }
        if let Ok(libraries) = self.core.libraries(viewer).await {
            known.libraries = libraries.into_iter().map(|l| l.name).collect();
        }
        known
    }
}

impl LogsApi for App {
    async fn get_log_settings(&self, caller: Caller) -> Outcome<LogSettings> {
        Ok(self.log_settings(&caller).await?.into())
    }

    async fn change_log_settings(&self, caller: Caller, body: LogSettingsChange) -> Outcome<LogSettings> {
        let diag = self.logs()?;
        self.admin_path(&caller, body.dir.as_deref().unwrap_or_default(), "/dir")?;
        let change = diag::LogChange {
            on: body.on,
            level: body.level,
            dir: body.dir,
            levels: body.levels.map(|v| v.into_iter().map(|l| (l.area, l.level)).collect()),
            modules: body.modules.map(|v| {
                v.into_iter()
                    .map(|m| (m.id, diag::ModuleChange { level: m.level, topics: m.topics }))
                    .collect::<BTreeMap<_, _>>()
            }),
            modules_seen: body.modules_seen.unwrap_or(false),
            // The contract keeps it from 0 to 240.
            record_minutes: body.record_minutes.map(|m| u32::try_from(m).unwrap_or(0)),
            flight: body.flight,
            trace: body.trace,
        };
        diag.change(change).await.map_err(failed)?;
        Ok(self.log_settings(&caller).await?.into())
    }

    async fn download_log_bundle(&self, caller: Caller, query: DownloadLogBundleQuery) -> Outcome<Response> {
        let asked = diag::BundleAsked {
            days: query.days.and_then(|d| u32::try_from(d).ok()).unwrap_or(3),
            sanitize: query.sanitize.unwrap_or(true),
            known: self.known(&caller).await,
            extra: self.bundle_files().await,
        };
        let (name, zip) = self.logs()?.bundle(asked).await.map_err(failed)?;
        let mut response = (StatusCode::OK, zip).into_response();
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if let Ok(v) = HeaderValue::from_str(&attachment(&name).1) {
            headers.insert(header::CONTENT_DISPOSITION, v);
        }
        Ok(response.into())
    }

    async fn preview_log_bundle(&self, caller: Caller, query: PreviewLogBundleQuery) -> Outcome<BundlePreview> {
        let asked = diag::BundleAsked {
            days: query.days.and_then(|d| u32::try_from(d).ok()).unwrap_or(3),
            sanitize: query.sanitize.unwrap_or(true),
            known: self.known(&caller).await,
            extra: self.bundle_files().await,
        };
        let preview = self.logs()?.bundle_preview(asked).await.map_err(failed)?;
        Ok(same::<_, BundlePreview>(&preview)?.into())
    }

    async fn report_client_errors(&self, caller: Caller, body: ClientReport) -> Outcome<()> {
        let diag = self.logs()?;
        let account = &caller.viewer()?.account;
        let report = diag::ClientReport {
            app: body.app.unwrap_or_default(),
            version: body.version.unwrap_or_default(),
            device: body.device.unwrap_or_default(),
            events: body
                .events
                .into_iter()
                .map(|e| diag::ClientEvent {
                    level: e.level.unwrap_or_else(|| "error".into()),
                    kind: e.kind.unwrap_or_default(),
                    message: e.message,
                    stack: e.stack.unwrap_or_default(),
                    page: e.page.unwrap_or_default(),
                    session: e.session.unwrap_or_default(),
                    request: e.request.unwrap_or_default(),
                    module: e.module.unwrap_or_default(),
                    count: e.count.and_then(|c| u32::try_from(c).ok()).unwrap_or(1),
                })
                .collect(),
        };
        diag.client_report(account.id, &account.name, caller.agent.as_deref().unwrap_or_default(), &report)
            .map_err(failed)?;
        Ok(().into())
    }

    async fn list_crashes(&self, _: Caller) -> Outcome<CrashList> {
        Ok(CrashList { crashes: same(&self.logs()?.crashes())? }.into())
    }

    async fn get_crash(&self, _: Caller, crash_id: String, query: GetCrashQuery) -> Outcome<Response> {
        let body = self.logs()?.crash(&crash_id).map_err(failed)?;
        let extra = if flag(query.download) { vec![attachment(&format!("{crash_id}.txt"))] } else { Vec::new() };
        Ok(text(body, &extra).into())
    }

    async fn delete_crash(&self, _: Caller, crash_id: String) -> Outcome<()> {
        self.logs()?.crash_delete(&crash_id).map_err(failed)?;
        Ok(().into())
    }

    async fn mark_crash_seen(&self, _: Caller, crash_id: String) -> Outcome<()> {
        self.logs()?.crash_seen(&crash_id).map_err(failed)?;
        Ok(().into())
    }

    async fn download_crash_part(&self, _: Caller, crash_id: String, part: String) -> Outcome<Response> {
        let found = self.logs()?.crash_part(&crash_id, &part).map_err(failed)?;
        let bytes = tokio::fs::read(&found.path).await.map_err(|_| Problem::not_found())?;
        let body = String::from_utf8_lossy(&bytes).into_owned();
        Ok(text(body, &[attachment(&format!("{crash_id}.{part}"))]).into())
    }

    async fn search_log_entries(&self, _: Caller, query: SearchLogEntriesQuery) -> Outcome<LogPage> {
        let asked = diag::EntriesAsked {
            level: query.level,
            cat: query
                .cat
                .map(|c| c.split(',').filter(|s| !s.is_empty()).map(str::to_owned).collect())
                .unwrap_or_default(),
            session: query.session,
            module: query.module,
            kind: query.kind,
            q: query.q,
            after: query.after.and_then(|a| u64::try_from(a).ok()),
            before: query.before,
            limit: query.limit.and_then(|l| u32::try_from(l).ok()),
            history: flag(query.history),
        };
        let page = self.logs()?.entries(asked).await.map_err(failed)?;
        Ok(same::<_, LogPage>(&page)?.into())
    }

    async fn download_log_file(&self, _: Caller, name: String) -> Outcome<Response> {
        let rx = self.logs()?.log_file(&name).await.map_err(failed)?;
        // Fused: compressing asks once more after the end, which `unfold` alone answers by panicking.
        let pieces =
            stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|chunk| (chunk.map(Bytes::from), rx)) });
        let body = Body::from_stream(pieces.fuse());
        let headers = [
            (header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ];
        let mut response = (headers, body).into_response();
        if let Ok(v) = HeaderValue::from_str(&attachment(&name).1) {
            response.headers_mut().insert(header::CONTENT_DISPOSITION, v);
        }
        Ok(response.into())
    }

    async fn open_log_folder(&self, caller: Caller) -> Outcome<()> {
        let diag = self.logs()?;
        if !caller.origin.here {
            return Err(Problem::new(
                StatusCode::NOT_IMPLEMENTED,
                "not_here",
                "The folder can only be opened on the server's own screen",
            )
            .detail("Open it from the server's own computer, or download the logs instead."));
        }
        open_folder(&diag.log_dir()).map_err(|e| {
            Problem::new(StatusCode::NOT_IMPLEMENTED, "cannot_open", "The folder couldn't be opened")
                .detail(e.to_string())
        })?;
        Ok(().into())
    }

    async fn save_log_evidence(&self, caller: Caller, body: SaveRequest) -> Outcome<Crash> {
        let who = caller.viewer()?.account.name.clone();
        let made = self.logs()?.save(&who, body.note.as_deref().unwrap_or_default()).await.map_err(failed)?;
        Ok(same::<_, Crash>(&made)?.into())
    }

    async fn get_log_summary(&self, caller: Caller) -> Outcome<LogSummary> {
        let mut libraries = BTreeMap::new();
        for l in self.core.libraries(caller.viewer()?).await.map_err(problem)? {
            *libraries.entry(l.kind.word().to_owned()).or_insert(0usize) += 1;
        }
        let summary = self.logs()?.summary(libraries).await;
        Ok(same::<_, LogSummary>(&summary)?.into())
    }
}

impl SystemApi for App {
    async fn get_system(&self, _: Caller) -> Outcome<SystemFacts> {
        let address = self.network.address();
        let facts = self.system()?.system(address.ip(), address.port()).await;
        Ok(same::<_, SystemFacts>(&facts)?.into())
    }

    async fn get_metrics_catalog(&self, caller: Caller) -> Outcome<MetricsCatalog> {
        let diag = self.system()?;
        let (visible, full) = self.metrics_access(&caller).await?;
        let mut view = serde_json::json!({
            "access": { "visible": visible, "full": full },
            "sections": [], "series": [], "ranges": [], "everySec": 2,
        });
        if visible {
            let catalog = serde_json::to_value(diag.catalog(full).await).map_err(|e| Problem::internal(&e))?;
            view["sections"] = catalog["sections"].clone();
            view["series"] = catalog["series"].clone();
            view["ranges"] = catalog["ranges"].clone();
        }
        Ok(serde_json::from_value::<MetricsCatalog>(view).map_err(|e| Problem::internal(&e))?.into())
    }

    async fn get_metrics_drives(&self, _: Caller) -> Outcome<DriveList> {
        Ok(DriveList { drives: same(&self.system()?.drives().await)? }.into())
    }

    async fn get_metrics_history(&self, _: Caller, query: GetMetricsHistoryQuery) -> Outcome<MetricsHistory> {
        let series: Vec<String> =
            query.series.unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(str::to_owned).collect();
        let history = self.system()?.history(&query.range, &series).await.map_err(failed)?;
        Ok(same::<_, MetricsHistory>(&history)?.into())
    }

    async fn get_metrics_now(&self, caller: Caller, query: GetMetricsNowQuery) -> Outcome<MetricsNow> {
        let full = self.metrics_visible(&caller).await?;
        Ok(self.metrics_now(&caller, full, &query.sections).await?.into())
    }

    async fn get_metrics_report(&self, caller: Caller, query: GetMetricsReportQuery) -> Outcome<MetricsReport> {
        let full = self.metrics_visible(&caller).await?;
        Ok(self.report(caller.viewer()?, full, flag(query.fresh)).await?.into())
    }

    async fn stream_metrics(&self, caller: Caller, query: StreamMetricsQuery) -> Outcome<Response> {
        let full = self.metrics_visible(&caller).await?;
        let diag = self.system()?.clone();
        let slot = diag.take_stream(caller.viewer()?.account.id).map_err(failed)?;
        let watch = diag.watch_metrics();
        let changed = diag.metrics_changed();
        let state = (self.clone(), caller, full, query.sections, changed, true, (slot, watch));
        let body = stream::unfold(state, |(app, caller, full, sections, mut changed, first, keep)| async move {
            if !first {
                let quiet = tokio::time::sleep(std::time::Duration::from_secs(30));
                tokio::select! {
                    moved = changed.changed() => {
                        if moved.is_err() {
                            return None;
                        }
                    }
                    () = quiet => {
                        let beat = Bytes::from_static(b":\n\n");
                        return Some((Ok::<_, Infallible>(beat), (app, caller, full, sections, changed, false, keep)));
                    }
                }
            }
            if app.core.is_stopping() {
                return None;
            }
            let now = app.metrics_now(&caller, full, &sections).await.ok()?;
            let json = serde_json::to_string(&now).ok()?;
            let sent = Bytes::from(format!("event: sample\ndata: {json}\n\n"));
            Some((Ok(sent), (app, caller, full, sections, changed, false, keep)))
        });
        Ok(event_stream(body).into())
    }
}
