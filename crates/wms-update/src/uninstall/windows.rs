// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What Windows holds: the service, the installer's own record, firewall rules, startup entries, shortcuts, the
//! program folder and each account's data.

use std::path::{Path, PathBuf};

use super::{
    Env, Group, Plan, Step, action_item,
    data::{data_dir_from_command, plan_data_folder, plan_settings_files, plan_settings_folder},
    exists, file_item, is_dir, same_path,
    shared::plan_program_folder,
    with_gone,
};

const NAME: &str = "WittyMediaServer";
/// The entry in Installed apps. The installer writes it in HKCU or HKLM, with `ProductCode` in it.
pub(crate) const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\WittyMediaServer";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const SETTINGS_KEY: &str = r"Software\WittyWilla\WittyMediaServer";
const MAKER_KEY: &str = r"Software\WittyWilla";

/// Joins path parts one at a time, so the result is right on any system.
fn parts(base: &Path, names: &[&str]) -> PathBuf {
    names.iter().fold(base.to_path_buf(), |p, n| p.join(n))
}

/// Plans a Windows machine.
pub(crate) fn plan(e: &Env, pl: &mut Plan) {
    let sys32 = Path::new(&e.var("SystemRoot")).join("System32");
    let tool = |n: &str| sys32.join(n).to_string_lossy().into_owned();
    let program_files = Path::new(&e.var("ProgramFiles")).join(NAME);
    let program_data = Path::new(&e.var("ProgramData")).join(NAME);
    let (local_app, roaming) = (PathBuf::from(e.var("LOCALAPPDATA")), PathBuf::from(e.var("APPDATA")));
    let per_user = local_app.join("Programs").join(NAME);

    // What runs. A service that's registered is stopped first, whoever installed it.
    let sc = tool("sc.exe");
    if let Ok(out) = e.sys.run(&sc, &["qc", NAME]) {
        if let Some(d) = data_dir_from_command(&out) {
            plan_data_folder(e, pl, Path::new(&d), false, true);
        }
        let sys = e.sys.clone();
        let sc = sc.clone();
        pl.add(action_item("service", NAME, Group::Program, true, Step::Stop, move || {
            let _ = sys.run(&sc, &["stop", NAME]);
            sys.run(&sc, &["delete", NAME]).map(|_| ())
        }));
    }
    let mut roots: Vec<PathBuf> = vec![program_files.clone(), per_user.clone()];
    roots.extend(e.self_root.clone());
    for dir in roots {
        if !dir.as_os_str().is_empty() && is_dir(&dir) && exists(&dir.join(crate::layout::MARKER)) {
            let (sys, d) = (e.sys.clone(), dir.clone());
            pl.add(action_item(
                "running program",
                dir.to_string_lossy(),
                Group::Program,
                false,
                Step::Stop,
                move || {
                    sys.stop_programs_in(&d);
                    Ok(())
                },
            ));
        }
    }

    // The installer takes out what it put in, first: its database has to agree.
    for hive in ["HKLM", "HKCU"] {
        if let Some(code) = e.sys.reg_value(hive, UNINSTALL_KEY, "ProductCode").filter(|c| c.starts_with('{')) {
            let (sys, msiexec, product) = (e.sys.clone(), tool("msiexec.exe"), code.clone());
            pl.add(action_item(
                "Windows Installer product",
                code,
                Group::Program,
                hive == "HKLM",
                Step::Installer,
                move || {
                    match sys.run(&msiexec, &["/x", &product, "/qn", "/norestart"]) {
                        // 3010: done, and a restart will finish it.
                        Err(e) if e.contains("3010") => Ok(()),
                        other => other.map(|_| ()),
                    }
                },
            ));
        }
    }

    // Firewall rules, by name.
    let netsh = tool("netsh.exe");
    let rule_arg = format!("name={NAME}");
    let show = ["advfirewall", "firewall", "show", "rule", rule_arg.as_str()];
    if e.sys.run(&netsh, &show).is_ok_and(|out| out.contains(NAME)) {
        let (sys, program, rule) = (e.sys.clone(), netsh.clone(), rule_arg.clone());
        let item = action_item("firewall rule", NAME, Group::Program, true, Step::Files, move || {
            sys.run(&program, &["advfirewall", "firewall", "delete", "rule", &rule]).map(|_| ())
        });
        let (sys, program, rule) = (e.sys.clone(), netsh.clone(), rule_arg.clone());
        pl.add(with_gone(item, move || {
            sys.run(&program, &["advfirewall", "firewall", "show", "rule", &rule])
                .map_or(true, |out| !out.contains(NAME))
        }));
    }

    // Registry: starting at sign-in, and the Installed apps entry.
    for hive in ["HKCU", "HKLM"] {
        if e.sys.reg_value(hive, RUN_KEY, NAME).is_some() {
            let (sys, sys2) = (e.sys.clone(), e.sys.clone());
            let item = action_item(
                "start at sign-in",
                format!(r"{hive}\{RUN_KEY}\{NAME}"),
                Group::Program,
                hive == "HKLM",
                Step::Files,
                move || sys.reg_delete_value(hive, RUN_KEY, NAME),
            );
            pl.add(with_gone(item, move || sys2.reg_value(hive, RUN_KEY, NAME).is_none()));
        }
        if e.sys.reg_key_exists(hive, UNINSTALL_KEY) {
            let (sys, sys2) = (e.sys.clone(), e.sys.clone());
            let item = action_item(
                "Installed apps entry",
                format!(r"{hive}\{UNINSTALL_KEY}"),
                Group::Program,
                hive == "HKLM",
                Step::Files,
                move || sys.reg_delete_key(hive, UNINSTALL_KEY),
            );
            pl.add(with_gone(item, move || !sys2.reg_key_exists(hive, UNINSTALL_KEY)));
        }
    }

    // Where the installer remembers its answers. The maker's key goes only once it's empty: another of our products may
    // be using it.
    for hive in ["HKCU", "HKLM"] {
        if e.sys.reg_key_exists(hive, SETTINGS_KEY) {
            let (sys, sys2) = (e.sys.clone(), e.sys.clone());
            let item = action_item(
                "installer's choices",
                format!(r"{hive}\{SETTINGS_KEY}"),
                Group::Program,
                hive == "HKLM",
                Step::EmptyFolders,
                move || {
                    sys.reg_delete_key(hive, SETTINGS_KEY)?;
                    let _ = sys.reg_delete_key(hive, MAKER_KEY);
                    Ok(())
                },
            );
            pl.add(with_gone(item, move || !sys2.reg_key_exists(hive, SETTINGS_KEY)));
        }
    }

    // Shortcuts, in this account and for everyone.
    let lnk = format!("{NAME}.lnk");
    let start_menu =
        |base: String| parts(Path::new(&base), &["Microsoft", "Windows", "Start Menu", "Programs"]).join(&lnk);
    for (path, admin) in [
        (start_menu(e.var("APPDATA")), false),
        (start_menu(e.var("ProgramData")), true),
        (Path::new(&e.var("USERPROFILE")).join("Desktop").join(&lnk), false),
        (Path::new(&e.var("PUBLIC")).join("Desktop").join(&lnk), true),
    ] {
        if exists(&path) {
            pl.add(file_item("shortcut", &path, Group::Program, admin));
        }
    }

    // The program, wherever it is.
    plan_program_folder(e, pl, &program_files, true);
    plan_program_folder(e, pl, &per_user, false);
    if let Some(root) = &e.self_root {
        plan_program_folder(e, pl, root, false);
    }

    // Library, accounts and settings.
    let from_env = e.var("WITTY_DATA_DIR");
    if !from_env.is_empty() {
        plan_data_folder(e, pl, Path::new(&from_env), false, false);
    }
    plan_data_folder(e, pl, &local_app.join(NAME), true, false);
    plan_data_folder(e, pl, &program_data, true, true);
    if !roaming.as_os_str().is_empty() {
        let settings = roaming.join(NAME);
        plan_settings_folder(e, pl, &settings);
        plan_settings_files(pl, &settings);
    }

    // Other accounts on this computer used the app too: an administrator can clear those.
    let profile = PathBuf::from(e.var("USERPROFILE"));
    if e.is_admin
        && !profile.as_os_str().is_empty()
        && let Some(users) = profile.parent()
    {
        let mut bases: Vec<PathBuf> =
            std::fs::read_dir(users).into_iter().flatten().flatten().map(|d| d.path()).collect();
        bases.sort();
        for base in bases.into_iter().filter(|b| b.is_dir() && !same_path(b, &profile)) {
            plan_data_folder(e, pl, &base.join("AppData").join("Local").join(NAME), true, true);
            for p in [
                parts(&base, &["AppData", "Roaming", "Microsoft", "Windows", "Start Menu", "Programs"]).join(&lnk),
                base.join("Desktop").join(&lnk),
            ] {
                if exists(&p) {
                    pl.add(file_item("shortcut", &p, Group::Program, true));
                }
            }
        }
    }
}
