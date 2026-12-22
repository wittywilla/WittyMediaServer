// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The module checks: the list of installed modules, each installed version, installs that stopped partway, and
//! helper programs left running with no server.

use std::{collections::BTreeSet, fs, path::Path, time::Duration};

use wms_words::counted;

use super::{
    Area, Check, DoctorEnv, FixContext, FixData, FixError, FixOption, Issue, Safety, Severity,
    data::open_write,
    install::fix_processes,
    installed::{self, Wrong},
    number, proc,
    safety::older_than,
};

pub(super) fn checks() -> Vec<Check> {
    vec![
        Check {
            id: "module-state",
            area: Area::Modules,
            title: "Can the list of installed modules be read?",
            run: check_list,
            fix: None,
        },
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

// --------------------------------------------------------------- the list

fn check_list(env: &DoctorEnv) -> Vec<Issue> {
    match installed::read(env) {
        Ok(_) => vec![],
        Err(e) => vec![
            Issue::new(
                "module-state",
                Severity::Problem,
                Safety::Manual,
                "The list of installed modules can't be read",
            )
            .what(format!("The database has it, but {e}. No module runs until this is put right."))
            .steps([
                "Run the database checks: wittymediaserver doctor --only database",
                "If they find nothing, restore a backup from before this started, from Settings, Backup.",
            ]),
        ],
    }
}

// --------------------------------------------------------------- each installed version

fn check_versions(env: &DoctorEnv) -> Vec<Issue> {
    let Ok(modules) = installed::read(env) else { return vec![] }; // the check above says so
    let mut out = vec![];
    for m in &modules {
        let id = &m.id;
        let mut seen = BTreeSet::new();
        for ver in m.versions() {
            if !seen.insert(ver) {
                continue;
            }
            let in_use = ver == m.version;
            let folder = env.modules_dir().join(id).join(ver);
            // Off, with its files taken away: a fix here did that, and it waits to be installed again.
            if in_use && !m.enabled && !folder.exists() {
                continue;
            }
            let key = in_use.then_some(m.signed_by.as_str());
            let Some(wrong) = installed::wrong_with(&folder, key, &env.version) else { continue };
            if in_use && m.any_server && matches!(wrong, Wrong::Version(_)) {
                continue; // an administrator was told, and wanted it
            }
            let mut severity = if in_use { Severity::Problem } else { Severity::Info };
            let (title, mut what) = match wrong {
                Wrong::Signature(why) => (
                    format!("{id} {ver} isn't as its publisher signed it"),
                    format!(
                        "Its files don't match what was signed: {why}. Something changed them after it was installed."
                    ),
                ),
                Wrong::Version(why) => {
                    if in_use {
                        severity = Severity::Warn;
                    }
                    (format!("{id} {ver} isn't for this server"), format!("{why}."))
                }
                Wrong::Missing(why) => {
                    (format!("{id} {ver} is incomplete"), format!("It's listed as installed, but {why}."))
                }
            };
            if !in_use {
                what.push_str(" It isn't the version in use.");
            }
            let mut issue = Issue::new(format!("module-versions:{id}:{ver}"), severity, Safety::Safe, title)
                .exclusive(env.modules.is_none())
                .what(what)
                .fix("Takes this version out of use, and moves its files to the safety copy. The module goes back to the version before it, if there is one that works. Its settings and data stay. It's off until you turn it on in Settings, Module store, or install it again.")
                .data(FixData::Version { id: id.clone(), version: ver.to_owned(), in_use });
            if in_use {
                // Inside the server there is nothing to download a module with, so it isn't offered there.
                let offered = !env.in_server || env.modules.is_some();
                issue.options = vec![FixOption {
                    id: "reinstall".into(),
                    label: "Reinstall it".into(),
                    what: "Also downloads this module's newest compatible version from its publisher. Nothing is downloaded unless you choose this.".into(),
                    network: true,
                }];
                issue.options.retain(|_| offered);
                issue.steps = vec![format!(
                    "To reinstall afterwards: wittymediaserver doctor reinstall {id}, or use the Modules page in Settings."
                )];
            }
            out.push(issue);
        }
        for (ver, why) in &m.failed {
            out.push(
                Issue::new(
                    format!("module-versions:{id}:blocked:{ver}"),
                    Severity::Info,
                    Safety::Manual,
                    format!("{id} {ver} was taken out of use"),
                )
                .what(format!("The server stopped using it, because: {why}. It isn't chosen again by itself.")),
            );
        }
    }
    out
}

fn fix_version(env: &DoctorEnv, issue: &Issue, ctx: &mut FixContext) -> Result<String, FixError> {
    let FixData::Version { id, version, in_use } = &issue.data else {
        return Err(FixError::said("run the check again first"));
    };
    let folder = env.modules_dir().join(id).join(version);
    let mut said = String::new();
    if let Some(ops) = &env.modules {
        // The running server runs the module, and has to make this change itself.
        if *in_use {
            if ops.rollback(id).is_ok() {
                said = format!("{id} went back to the version before.");
            } else {
                ops.turn_off(id).map_err(FixError::Said)?;
                said = format!("{id} is off until it's installed again.");
            }
        }
    } else {
        let modules = installed::read(env).map_err(FixError::Said)?;
        let Some(m) = modules.iter().find(|m| m.id == *id) else {
            return Err(FixError::said("run the check again first"));
        };
        let now = installed::forget(&mut open_write(env)?, env, m, version)?;
        if *in_use {
            said = match now {
                Some(now) => {
                    format!("{id} went back to {now}, and is off until you turn it on in Settings, Module store.")
                }
                None => format!("{id} is off until it's installed again."),
            };
        }
    }
    ctx.remove(env, &folder)?;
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
    // Without the list, nothing says which files are in use.
    let (Ok(modules), Ok(entries)) = (installed::read(env), fs::read_dir(env.modules_dir())) else { return vec![] };
    let mut found = vec![];
    let mut names = vec![];
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else { continue };
        if !kind.is_dir() {
            // A package on its way in: the server keeps nothing else here.
            if older_than(&entry.path(), WORK_AGE) {
                found.push(entry.path());
                names.push(format!("{name}: a package that wasn't installed"));
            }
            continue;
        }
        if name.starts_with('.') {
            // What an install unpacks into, before it's known which module it is.
            if older_than(&entry.path(), WORK_AGE) {
                found.push(entry.path());
                names.push("an install that stopped partway".into());
            }
            continue;
        }
        let used: BTreeSet<&str> = modules.iter().filter(|m| m.id == name).flat_map(|m| m.versions()).collect();
        for version in fs::read_dir(entry.path()).into_iter().flatten().flatten() {
            let v = version.file_name().to_string_lossy().into_owned();
            if used.contains(v.as_str()) || !older_than(&version.path(), WORK_AGE) {
                continue;
            }
            found.push(version.path());
            names.push(if v.starts_with('.') {
                format!("{name}: an install that stopped partway")
            } else {
                format!("{name} {v}: installed files nothing uses")
            });
        }
    }
    if found.is_empty() {
        return vec![];
    }
    vec![
        Issue::new("module-updates", Severity::Warn, Safety::Safe, "A module update stopped partway")
            .count(found.len())
            .names(names)
            .what(counted("{count} leftover from an install or update that didn't finish. The module itself carries on with the version it had.", "{count} leftovers from an install or update that didn't finish. The module itself carries on with the version it had.", number(found.len())))
            .fix("Moves them to the safety copy. No version in use is touched, and the update can be tried again.")
            .data(FixData::Paths(found)),
    ]
}

fn fix_work(env: &DoctorEnv, issue: &Issue, ctx: &mut FixContext) -> Result<String, FixError> {
    let FixData::Paths(paths) = &issue.data else { return Err(FixError::said("run the check again first")) };
    for p in paths {
        ctx.remove(env, p)?;
    }
    Ok(counted(
        "{count} leftover was moved to the safety copy.",
        "{count} leftovers were moved to the safety copy.",
        number(paths.len()),
    ))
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
            .what(counted("{count} helper is left from a server that stopped. They use memory, and can hold files open.", "{count} helpers are left from a server that stopped. They use memory, and can hold files open.", number(found.len())))
            .fix("Ends them. Only programs running from this data folder's modules are touched, and each is checked again just before.")
            .data(FixData::Procs(found)),
    ]
}
