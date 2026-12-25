// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What in the libraries needs a look.

use std::time::Duration;

use http::StatusCode;
use wms_api::{Outcome, Problem, server::HealthApi};
use wms_library as lib;
use wms_scan::sidecars::health as report;

use super::*;
use crate::{App, Caller};

/// Files the check of sidecars reads at most, and for how long.
const CHECK_FILES: usize = 20_000;
const CHECK_TIME: Duration = Duration::from_secs(120);
/// Rows a section shows when nothing is asked.
const ROWS: usize = 25;

fn id(n: i64) -> String {
    n.to_string()
}

fn row(r: report::Row) -> HealthRow {
    HealthRow {
        key: r.key,
        target: r.target,
        id: id(r.id),
        library_id: id(r.library_id),
        title: r.title,
        year: r.year,
        path: r.path,
        detail: r.detail,
        members: r
            .members
            .into_iter()
            .map(|m| HealthMember { id: id(m.id), title: m.title, path: m.path, height: m.height, size: m.size })
            .collect(),
        fixes: r.fixes.iter().filter_map(same).collect(),
    }
}

fn module_row(m: wms_modules::Ailing) -> HealthRow {
    let fix = if m.newer { HealthFixKind::Update } else { HealthFixKind::Open };
    HealthRow {
        key: format!("modules:{}", m.id),
        target: "module".into(),
        id: m.id,
        library_id: String::new(),
        title: m.name,
        year: None,
        path: String::new(),
        detail: m.why,
        members: Vec::new(),
        fixes: vec![fix],
    }
}

fn invalid(field: &str, words: &str) -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
        .detail(words)
        .field(field)
}

impl App {
    /// The libraries only a module can look after, whose module isn't installed or is off: worked out from what is
    /// installed now, so it says the same after a restart.
    async fn unscanned(&self) -> Result<Vec<(i64, Option<String>)>, Problem> {
        let held = match &self.modules {
            Some(modules) => modules.holders().await.map_err(|e| Problem::internal(&e))?,
            None => Vec::new(),
        };
        let mut out = Vec::new();
        for l in self.core.libraries_for_server().await.map_err(|e| Problem::internal(&e))? {
            // One a module made is that module's to fill.
            if let Some((_, module, running)) = held.iter().find(|(id, ..)| *id == l.id) {
                if !running {
                    out.push((l.id, Some(module.clone())));
                }
                continue;
            }
            let kind = l.kind.word();
            if lib::own_scan(kind) {
                continue;
            }
            let scanner = match &self.modules {
                Some(modules) => modules.scanned_by(kind).await.map_err(|e| Problem::internal(&e))?,
                None => None,
            };
            match scanner {
                Some(s) if s.on => {}
                scanner => out.push((l.id, scanner.map(|s| s.name))),
            }
        }
        Ok(out)
    }

    fn checking(&self) -> Result<bool, Problem> {
        let scan = self.scan()?;
        let held = scan.check.lock().map_err(|_| Problem::internal(&"the check's lock is broken"))?;
        Ok(held.as_ref().is_some_and(|h| !h.is_finished()))
    }
}

impl HealthApi for App {
    async fn get_library_health(&self, _: Caller, query: GetLibraryHealthQuery) -> Outcome<LibraryHealth> {
        let library = query.library.as_deref().map(number).transpose()?;
        let only = match query.section {
            None => None,
            Some(HealthSectionId::Unknown) => return Err(invalid("/section", "That isn't a part of the health page.")),
            Some(section) => serde_json::to_value(section).ok().and_then(|v| v.as_str().map(str::to_owned)),
        };
        let limit = query.limit.map_or(ROWS, |n| usize::try_from(n).unwrap_or(ROWS)).clamp(1, 500);
        let scanning = self.scanning().await?;
        let unscanned = self.unscanned().await?;
        let no_film_key = !self.core.settings().await.map_err(super::problem)?.tmdb_key_set;
        let asked = lib::HealthQuery { library, limit, only, scanning, unscanned, no_film_key };
        let found = self.library.health(asked).await.map_err(library_problem)?;
        let mut sections: Vec<HealthSection> = found
            .sections
            .into_iter()
            .filter_map(|s| {
                Some(HealthSection {
                    id: same(&s.id)?,
                    count: i64::try_from(s.count).unwrap_or(i64::MAX),
                    rows: s.rows.into_iter().map(row).collect(),
                    checked: s.checked.map(when),
                })
            })
            .collect();
        // Modules belong to no library, so asking for one library leaves them out. The section may be there already, with
        // the libraries whose module is gone.
        if library.is_none() && matches!(query.section, None | Some(HealthSectionId::Modules)) {
            if let Some(modules) = self.modules.as_ref() {
                let ailing = modules.ailing().await.map_err(super::modules::trouble)?;
                let count = i64::try_from(ailing.len()).unwrap_or(i64::MAX);
                let rows = ailing.into_iter().map(module_row);
                match sections.iter_mut().find(|s| s.id == HealthSectionId::Modules) {
                    Some(there) => {
                        there.count = there.count.saturating_add(count);
                        let room = limit.saturating_sub(there.rows.len());
                        there.rows.extend(rows.take(room));
                    }
                    None => sections.push(HealthSection {
                        id: HealthSectionId::Modules,
                        count,
                        rows: rows.take(limit).collect(),
                        checked: None,
                    }),
                }
            }
        }
        Ok(LibraryHealth {
            sections,
            set_aside: i64::try_from(found.set_aside).unwrap_or(i64::MAX),
            scanning: found.scanning.into_iter().map(id).collect(),
            check: HealthCheckState { running: self.checking()?, started: None },
        }
        .into())
    }

    async fn start_health_check(&self, _: Caller, query: StartHealthCheckQuery) -> Outcome<HealthCheckState> {
        let library = query.library.as_deref().map(number).transpose()?;
        let scan = self.scan()?;
        // Asking and starting are one step under the lock, so two askers at once don't start two checks.
        let mut held = scan.check.lock().map_err(|_| Problem::internal(&"the check's lock is broken"))?;
        if held.as_ref().is_some_and(|h| !h.is_finished()) {
            return Ok(HealthCheckState { running: true, started: Some(false) }.into());
        }
        let library_rows = self.library.clone();
        let gate = scan.check_gate.lock().ok().and_then(|g| g.clone());
        let task = tokio::spawn(async move {
            if let Some(gate) = gate {
                gate.notified().await;
            }
            // Whatever it finds is kept for the page; a check that fails has nothing to keep.
            let _ = library_rows.health_check_sidecars(library, CHECK_FILES, CHECK_TIME).await;
        });
        *held = Some(task);
        Ok(HealthCheckState { running: true, started: Some(true) }.into())
    }

    async fn stop_health_check(&self, _: Caller) -> Outcome<()> {
        let scan = self.scan()?;
        if let Some(task) = scan.check.lock().map_err(|_| Problem::internal(&"the check's lock is broken"))?.take() {
            task.abort();
        }
        Ok(().into())
    }

    async fn fix_library_health(&self, caller: Caller, body: HealthFix) -> Outcome<()> {
        match body.action {
            HealthFixAction::Forget => {
                let target = body.target.as_deref().unwrap_or_default();
                if !matches!(target, "item" | "show") {
                    return Err(invalid("/target", "Choose a title or a show."));
                }
                let title = number(body.id.as_deref().ok_or_else(|| invalid("/id", "Which title?"))?)?;
                let songs = self.library.song_paths(vec![title]).await.map_err(library_problem)?;
                if !self.library.forget_title(title).await.map_err(library_problem)? {
                    return Err(Problem::new(StatusCode::CONFLICT, "file_present", "Its file is still there")
                        .detail("A title is forgotten only when its file has gone."));
                }
                self.karaoke_forget(songs).await;
            }
            HealthFixAction::Versions => {
                let ids = body.ids.as_deref().unwrap_or_default();
                let ids = ids.iter().map(|i| number(i)).collect::<Result<Vec<_>, _>>()?;
                self.library.make_versions(&ids).await.map_err(library_problem)?;
            }
            HealthFixAction::Probe => {
                let item = number(body.id.as_deref().ok_or_else(|| invalid("/id", "Which title?"))?)?;
                let file = self.library.first_file(item).await.map_err(library_problem)?;
                let Some(read) = self.scan()?.probe(&file).await else {
                    return Err(Problem::new(StatusCode::CONFLICT, "no_ffprobe", "ffprobe isn't installed")
                        .detail("Files can't be read again without FFmpeg."));
                };
                let still = |failure: &str, info: Option<&wms_media::MediaInfo>| {
                    let said = wms_media::unreadable::explain(std::path::Path::new(&file), failure, info);
                    Problem::new(StatusCode::BAD_GATEWAY, "unreadable", "The file still can't be read")
                        .detail(format!("{} {}", said.detail, said.fix))
                };
                let info = read.map_err(|e| still(&e.to_string(), None))?;
                if wms_media::unreadable::has_nothing_to_decode(&info) {
                    return Err(still("", Some(&info)));
                }
                self.library.store_probe(item, &info).await.map_err(library_problem)?;
            }
            HealthFixAction::Setaside => {
                let key = body.key.as_deref().filter(|k| !k.is_empty());
                let key = key.ok_or_else(|| invalid("/key", "Which problem?"))?;
                self.library.health_set_aside(key, true).await.map_err(library_problem)?;
            }
            HealthFixAction::Bringback => match body.key.as_deref().filter(|k| !k.is_empty()) {
                Some(key) => self.library.health_set_aside(key, false).await.map_err(library_problem)?,
                None => self.library.health_bring_back_all().await.map_err(library_problem)?,
            },
            HealthFixAction::Allow => {
                let item = number(body.id.as_deref().ok_or_else(|| invalid("/id", "Which title?"))?)?;
                let country = self.core.settings().await.map_err(super::problem)?.rating_country;
                let s = self.scan.sources().await.map_err(super::problem)?;
                let by = super::meta::account_of(&caller)?;
                self.library.allow_for_all(item, country, by, &s).await.map_err(library_problem)?;
                self.persist(item, &s).await;
            }
            HealthFixAction::Unknown => return Err(invalid("/action", "That fix isn't known.")),
        }
        Ok(().into())
    }
}
