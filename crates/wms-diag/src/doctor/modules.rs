// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The module checks: each installed version, updates that stopped partway, and
//! helper programs left running with no server.

use std::{fs, path::Path, time::Duration};

use super::{
    Area, Check, DoctorEnv, FixContext, FixData, FixError, FixOption, Issue, Safety, Severity, count_of,
    env::{ModuleProblemKind, check_installed, forget_version},
    install::fix_processes,
    proc,
    safety::older_than,
};

pub(super) fn checks() -> Vec<Check> {
    vec![
        Check {
            id: "module-versions",
            area: Area::Modules,
            title: "Is each installed module whole, signed and right for this server?",
            run: check_versions,
            fix: Some(fix_version),
        },
        Check {
            id: "module-updates",
            area: Area::Modules,
            title: "Did a module update stop partway?",
            run: check_work,
            fix: Some(fix_work),
        },
        Check {
            id: "module-helpers",
            area: Area::Modules,
            title: "Are any module helpers still running with no server?",
            run: check_helpers,
            fix: Some(fix_processes),
        },
    ]
}

// --------------------------------------------------------------- each installed version

fn check_versions(env: &DoctorEnv) -> Vec<Issue> {
    let states = env.module_versions();
    let mut out = vec![];
    for (id, st) in &states {
        let mut seen: Vec<&str> = vec![];
        for ver in [&st.active, &st.previous, &st.pending] {
            if ver.is_empty() || seen.contains(&ver.as_str()) {
                continue;
            }
            seen.push(ver);
            // The one before can be another maker's, when an administrator chose that.
            let server = Some(env.version.as_str()).filter(|_| *ver != st.active || !st.any_server);
            let key = (*ver == st.active).then_some(st.signed_by.as_str());
            let Some(p) = check_installed(&env.module_folder(id, ver), key, server) else {
                continue;
            };
            let in_use = *ver == st.active;
            let mut severity = if in_use { Severity::Problem } else { Severity::Info };
            let (title, mut what) = match p.kind {
                ModuleProblemKind::Signature => (
                    format!("{id} {ver} fails its signature check"),
                    format!(
                        "Its files don't match what its publisher signed: {}. The server refuses to run it.",
                        p.message
                    ),
                ),
                ModuleProblemKind::Version => {
                    if in_use {
                        severity = Severity::Warn;
                    }
                    (format!("{id} {ver} isn't for this server"), format!("{}. The server won't run it.", p.message))
                }
                ModuleProblemKind::Missing => {
                    (format!("{id} {ver} is incomplete"), format!("It's listed as installed, but {}.", p.message))
                }
            };
            if in_use {
                what.push_str(" Until this is fixed it may not run.");
            }
            let mut issue = Issue::new(format!("module-versions:{id}:{ver}"), severity, Safety::Safe, title)
                .exclusive(env.modules.is_none())
                .what(what)
                .fix("Takes this version out of use, and moves its files to the safety copy. The module goes back to the version before it, turned off until you agree to what that one asks for. With none, it's out of use until you install it again.")
                .data(FixData::Version { id: id.clone(), version: ver.clone(), in_use });
            if in_use {
                issue.options = vec![FixOption {
                    id: "reinstall".into(),
                    label: "Reinstall it".into(),
                    what: "Also downloads this module's newest compatible version from its publisher. Nothing is downloaded unless you choose this.".into(),
                    network: true,
                }];
                issue.steps = vec![format!(
                    "To reinstall afterwards: wittymediaserver doctor reinstall {id}, or use the Modules page in Settings."
                )];
            }
            out.push(issue);
        }
        for (ver, why) in &st.blocked {
            out.push(
                Issue::new(
                    format!("module-versions:{id}:blocked:{ver}"),
                    Severity::Info,
                    Safety::Manual,
                    format!("{id} {ver} was taken out of use"),
                )
                .what(format!(
                    "The server stopped using it, because: {why}. A newer version clears this when it installs."
                )),
            );
        }
    }
    out
}

fn fix_version(env: &DoctorEnv, issue: &Issue, ctx: &mut FixContext) -> Result<String, FixError> {
    let FixData::Version { id, version, in_use } = &issue.data else {
        return Err(FixError::said("run the check again first"));
    };
    let mut said = String::new();
    if let Some(ops) = &env.modules {
        // The running server holds its choices in memory, and has to make this change itself.
        if *in_use {
            if ops.rollback(id).is_ok() {
                said = format!("{id} went back to the version before.");
            } else {
                ops.turn_off(id).map_err(FixError::Said)?;
                said = format!("{id} is turned off until it's installed again.");
            }
        }
    } else {
        // Read again afterwards, not from what was open before.
        env.close_db();
        let c = env.open_write().map_err(|_| FixError::said("the database can't be opened"))?;
        let now = forget_version(&c, id, version).map_err(|e| FixError::Said(e.to_string()))?;
        if *in_use {
            said = if now.is_empty() {
                format!("{id} is out of use until it's installed again.")
            } else {
                format!("{id} went back to {now}, and is turned off until you turn it on.")
            };
        }
    }
    ctx.remove(env, &env.module_folder(id, version))?;
    if said.is_empty() {
        said = format!("{id} {version} was taken out.");
    }
    if ctx.option == "reinstall" {
        let Some(ops) = &env.modules else {
            return Ok(format!("{said} To reinstall it: wittymediaserver doctor reinstall {id}"));
        };
        match ops.install(id) {
            Err(e) => return Ok(format!("{said} Reinstalling it didn't work: {e}. The Modules page can try again.")),
            Ok(()) => said.push_str(" Its reinstall has started: the Modules page shows how it's going."),
        }
    }
    Ok(said)
}

// --------------------------------------------------------------- interrupted updates

const WORK_AGE: Duration = Duration::from_secs(3600);

fn check_work(env: &DoctorEnv) -> Vec<Issue> {
    let dir = env.modules_dir();
    let Ok(entries) = fs::read_dir(&dir) else { return vec![] };
    // Files nothing refers to can only be told from those in use when the list can be read.
    let readable = env.with_read(super::env::module_versions).is_ok_and(|m| m.is_ok());
    let states = env.module_versions();
    let mut found = vec![];
    let mut names = vec![];
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if name.starts_with('.') {
            // What an install works in, and a package on its way in. A server removes these as it starts.
            if older_than(&path, WORK_AGE) {
                found.push(path);
                names.push("an install that stopped partway".into());
            }
            continue;
        }
        if !readable || !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(versions) = fs::read_dir(&path) else { continue };
        let st = states.get(&name).cloned().unwrap_or_default();
        for v in versions.flatten() {
            let n = v.file_name().to_string_lossy().into_owned();
            if ![&st.active, &st.previous, &st.pending].contains(&&n) && older_than(&v.path(), WORK_AGE) {
                found.push(v.path());
                names.push(format!("{name} {n}: installed files nothing uses"));
            }
        }
    }
    if found.is_empty() {
        return vec![];
    }
    vec![
        Issue::new("module-updates", Severity::Warn, Safety::Safe, "A module update stopped partway")
            .count(found.len())
            .names(names)
            .what(format!(
                "{} from an install or update that didn't finish. The module itself carries on with the version it had.",
                count_of(found.len(), "leftover", "leftovers")
            ))
            .fix("Moves them to the safety copy. No version in use is touched, and the update can be tried again.")
            .data(FixData::Paths(found)),
    ]
}

fn fix_work(env: &DoctorEnv, issue: &Issue, ctx: &mut FixContext) -> Result<String, FixError> {
    let FixData::Paths(paths) = &issue.data else { return Err(FixError::said("run the check again first")) };
    for p in paths {
        ctx.remove(env, p)?;
    }
    Ok(format!("{} moved to the safety copy.", count_of(paths.len(), "leftover was", "leftovers were")))
}

// --------------------------------------------------------------- helpers with no server

fn check_helpers(env: &DoctorEnv) -> Vec<Issue> {
    if env.server_up() {
        return vec![]; // they're that server's, and it looks after them
    }
    let found = proc::helpers_of(&proc::list_processes(), &env.modules_dir());
    if found.is_empty() {
        return vec![];
    }
    let names = found
        .iter()
        .map(|p| format!("process {}: {}", p.pid, Path::new(&p.exe).file_name().unwrap_or_default().to_string_lossy()))
        .collect();
    vec![
        Issue::new("module-helpers", Severity::Warn, Safety::Safe, "Module helpers are running with no server")
            .count(found.len())
            .names(names)
            .what(format!(
                "{} left from a server that stopped. They use memory, and can hold files open.",
                count_of(found.len(), "helper is", "helpers are")
            ))
            .fix("Ends them. Only programs running from this data folder's modules are touched, and each is checked again just before.")
            .data(FixData::Procs(found)),
    ]
}
