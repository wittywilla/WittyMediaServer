// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The repair page: the doctor inside the server. Administrators only. The looking and fixing are in
//! `wms_diag::doctor`, and run on a blocking thread while the page watches.

use std::path::Path;

use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::RepairApi};
use wms_diag::doctor::{self, Doing, FixError, Refused};
use wms_words::Words;

use super::*;
use crate::{App, Caller};

fn busy() -> Problem {
    Problem::new(StatusCode::CONFLICT, "busy", "A check or repair is already running").detail("Wait for it to finish.")
}

fn refused(why: Refused) -> Problem {
    let conflict = |code: &'static str, title: &str| Problem::new(StatusCode::CONFLICT, code, title);
    let bad = |title: &str| Problem::new(StatusCode::BAD_REQUEST, "invalid", title);
    match why {
        Refused::NotChecked => conflict("not_checked", "Run the check first"),
        Refused::NoSuchIssue(key) => bad("The last check found nothing by that name").detail(key).field("/keys"),
        Refused::NotFixable(key) => bad("Only a person can fix that one").detail(key).field("/keys"),
        Refused::NoSuchOption => bad("That choice isn't offered")
            .detail("Name one issue, and one of the choices it offers, without fixing every safe one as well.")
            .field("/option"),
        Refused::NothingToFix => conflict("nothing_to_fix", "There is nothing to fix"),
    }
}

fn number_of(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn small(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn area(a: doctor::Area) -> RepairArea {
    match a {
        doctor::Area::Data => RepairArea::Data,
        doctor::Area::Metadata => RepairArea::Metadata,
        doctor::Area::Modules => RepairArea::Modules,
        doctor::Area::Install => RepairArea::Install,
        doctor::Area::Features => RepairArea::Features,
    }
}

fn filled(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

fn issue(i: doctor::Issue) -> RepairIssue {
    let can_fix = i.can_fix();
    RepairIssue {
        key: i.key,
        check: i.check,
        area: area(i.area),
        severity: match i.severity {
            doctor::Severity::Ok => RepairSeverity::Ok,
            doctor::Severity::Info => RepairSeverity::Info,
            doctor::Severity::Warn => RepairSeverity::Warn,
            doctor::Severity::Problem => RepairSeverity::Problem,
        },
        title: i.title,
        what: i.what,
        fix: filled(i.fix),
        safety: match i.safety {
            doctor::Safety::Safe => RepairSafety::Safe,
            doctor::Safety::Careful => RepairSafety::Careful,
            doctor::Safety::Manual => RepairSafety::Manual,
        },
        can_fix,
        not_checked: i.not_checked,
        input: filled(i.input),
        steps: i.steps,
        details: i.details,
        names: i.names,
        count: (i.count > 0).then(|| number_of(i.count)),
        more: number_of(i.more),
        options: i
            .options
            .into_iter()
            .map(|o| RepairOption { id: o.id, label: o.label, what: o.what, network: o.network })
            .collect(),
    }
}

fn report(r: doctor::DoctorReport) -> RepairReport {
    RepairReport {
        at: when(i64::try_from(r.at / 1000).unwrap_or(0)),
        took_ms: i64::try_from(r.took_ms).unwrap_or(i64::MAX),
        checks: r
            .checks
            .into_iter()
            .map(|c| RepairChecked { id: c.id, area: area(c.area), title: c.title, found: small(c.found) })
            .collect(),
        issues: r.issues.into_iter().map(issue).collect(),
        problems: small(r.problems),
        warnings: small(r.warnings),
        notes: small(r.notes),
        fixable: small(r.fixable),
    }
}

fn page(v: doctor::View) -> RepairView {
    RepairView {
        available: doctor::all_checks()
            .into_iter()
            .map(|c| RepairCheckInfo { id: c.id.into(), area: area(c.area), title: c.title.into() })
            .collect(),
        running: v.running.map(|r| RepairRunning {
            doing: match r.doing {
                Doing::Check => RepairDoing::Check,
                Doing::Fix => RepairDoing::Fix,
                Doing::Remap => RepairDoing::Remap,
            },
            step: r.step,
            percent: r.percent.into(),
        }),
        report: v.report.map(report),
        results: v
            .results
            .into_iter()
            .map(|r| RepairFixResult {
                key: r.key,
                title: r.title,
                ok: r.ok,
                done: filled(r.done),
                error: filled(r.error),
                copy: filled(r.copy),
                restart: r.restart,
            })
            .collect(),
        restart_needed: v.restart_needed,
        copies: v.copies,
        last_repair: v.last_repair.map(|r| RepairOutcome {
            ok: r.ok,
            kept: filled(r.kept),
            error: filled(r.error),
            at: when(r.at),
        }),
    }
}

/// Says the page in someone's language: what the doctor found, not the files, rows and lines it lists.
fn say(v: &mut RepairView, words: &Words) {
    let mut put = |s: &mut String| words.put(s);
    v.available.iter_mut().for_each(|c| put(&mut c.title));
    v.running.iter_mut().for_each(|r| put(&mut r.step));
    if let Some(r) = &mut v.report {
        r.checks.iter_mut().for_each(|c| put(&mut c.title));
        for i in &mut r.issues {
            put(&mut i.title);
            put(&mut i.what);
            i.fix.iter_mut().chain(&mut i.steps).for_each(&mut put);
            for o in &mut i.options {
                put(&mut o.label);
                put(&mut o.what);
            }
        }
    }
    for r in &mut v.results {
        put(&mut r.title);
        r.done.iter_mut().chain(&mut r.error).for_each(&mut put);
    }
    v.last_repair.iter_mut().flat_map(|r| &mut r.error).for_each(put);
}

/// The new place of a moved folder is one on this computer, given in full. A network name such as `\\host\share` is
/// refused before anything looks at it, so that asking can't make the server call another machine.
fn moved_to(to: &str) -> Result<(), Problem> {
    let no = |detail: &str| {
        Err(Problem::new(StatusCode::BAD_REQUEST, "folder_refused", "That folder can't be used")
            .detail(detail)
            .field("/to"))
    };
    let to = to.trim();
    if to.starts_with("\\\\") || to.starts_with("//") {
        return no("Give a folder on this computer, not the name of another one.");
    }
    if !Path::new(to).is_absolute() {
        return no("The path has to be a whole one, starting at the top of a drive or the root.");
    }
    if !Path::new(to).is_dir() {
        return no("There's no such folder.");
    }
    Ok(())
}

impl App {
    fn doctor(&self) -> Result<&doctor::Service, Problem> {
        self.repair.as_ref().ok_or_else(|| unavailable("Repair isn't available on this server."))
    }

    async fn repair_page(&self, caller: &Caller) -> Result<RepairView, Problem> {
        let service = self.doctor()?.clone();
        let page = tokio::task::spawn_blocking(move || page(service.view())).await;
        let mut page = page.map_err(|e| Problem::internal(&e))?;
        say(&mut page, &caller.words(&self.core));
        Ok(page)
    }
}

impl RepairApi for App {
    async fn get_repair(&self, caller: Caller) -> Outcome<RepairView> {
        Ok(self.repair_page(&caller).await?.into())
    }

    async fn run_health_checks(&self, caller: Caller, body: RepairCheckRequest) -> Outcome<RepairView> {
        let only = body.only.unwrap_or_default();
        doctor::selected(&only).map_err(|words| {
            Problem::new(StatusCode::BAD_REQUEST, "unknown_check", "There's no such check").detail(words).field("/only")
        })?;
        let slot = self.doctor()?.claim(Doing::Check).map_err(|_| busy())?;
        tracing::info!(by = caller.viewer()?.account.id, "the health checks were asked for");
        tokio::task::spawn_blocking(move || slot.check(&only));
        Ok(self.repair_page(&caller).await?.into())
    }

    async fn apply_repair_fixes(&self, caller: Caller, body: RepairFixRequest) -> Outcome<RepairView> {
        let option = body.option.unwrap_or_default();
        let slot = self.doctor()?.claim(Doing::Fix).map_err(|_| busy())?;
        let chosen =
            slot.choose(&body.keys.unwrap_or_default(), body.all_safe.unwrap_or(false), &option).map_err(refused)?;
        // What isn't marked safe changes data, and a named choice does more than the plain fix: both take the password
        // again.
        if !option.is_empty() || chosen.iter().any(|i| i.safety != doctor::Safety::Safe) {
            caller.viewer()?.confirmed().map_err(problem)?;
        }
        tracing::warn!(by = caller.viewer()?.account.id, fixes = chosen.len(), "repairs were asked for");
        tokio::task::spawn_blocking(move || slot.fix(&chosen, &option));
        Ok(self.repair_page(&caller).await?.into())
    }

    async fn remap_folder(&self, caller: Caller, body: RemapRequest) -> Outcome<RemapPlan> {
        let service = self.doctor()?;
        if body.apply {
            caller.viewer()?.confirmed().map_err(problem)?;
        }
        moved_to(&body.to)?;
        let slot = service.claim(Doing::Remap).map_err(|_| busy())?;
        let (from, to, apply) = (body.from, body.to, body.apply);
        let plan = tokio::task::spawn_blocking(move || slot.remap(&from, &to, apply))
            .await
            .map_err(|e| Problem::internal(&e))?
            .map_err(|e| match e {
                FixError::Said(words) => {
                    Problem::new(StatusCode::CONFLICT, "not_moved", "Nothing was changed").detail(words)
                }
                other => Problem::internal(&other),
            })?;
        if plan.applied {
            tracing::warn!(by = caller.viewer()?.account.id, "a folder that moved was pointed at its new place");
        }
        Ok(witty_client_api::types::RemapPlan {
            from: plan.from,
            to: plan.to,
            roots: number_of(plan.roots),
            rows: number_of(plan.rows),
            checked: number_of(plan.checked),
            found: number_of(plan.found),
            sample: plan.sample,
            not_found: plan.not_found,
            can_apply: plan.can_apply,
            why: filled(plan.why).map(|why| caller.words(&self.core).say(&why).into_owned()),
            applied: plan.applied,
            copy: filled(plan.copy),
        }
        .into())
    }

    async fn restart_for_repair(&self, caller: Caller) -> Outcome<Restarting> {
        let service = self.doctor()?.clone();
        if service.busy() {
            return Err(busy());
        }
        let data = service.data().to_owned();
        let waiting = tokio::task::spawn_blocking(move || wms_backup::repair::pending(&data).is_some())
            .await
            .map_err(|e| Problem::internal(&e))?;
        if !waiting {
            return Err(Problem::new(StatusCode::CONFLICT, "nothing_waiting", "No repair is waiting for a restart"));
        }
        tracing::warn!(by = caller.viewer()?.account.id, "the server is restarting to finish a repair");
        self.restart_soon(wms_instance::StopReason::RestartSetting, "putting a rebuilt database in place");
        Ok(Restarting { restarting: true }.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_doctor_speaks_the_language_and_leaves_files_alone() {
        let mut found = doctor::Issue::new("a", doctor::Severity::Warn, doctor::Safety::Manual, "Settings");
        (found.what, found.names) = ("Settings".into(), vec!["Settings".into()]);
        let mut v = page(doctor::View {
            running: None,
            report: Some(doctor::DoctorReport {
                version: String::new(),
                at: 0,
                took_ms: 0,
                data: String::new(),
                server_running: true,
                checks: Vec::new(),
                issues: vec![found],
                problems: 0,
                warnings: 1,
                notes: 0,
                fixable: 0,
            }),
            results: Vec::new(),
            restart_needed: false,
            last_repair: None,
            copies: Vec::new(),
        });
        say(&mut v, &Words::of("de"));
        let issue = &v.report.expect("a report").issues[0];
        assert_eq!((issue.title.as_str(), issue.what.as_str()), ("Einstellungen", "Einstellungen"));
        assert_eq!(issue.names, ["Settings"]);
    }
}
