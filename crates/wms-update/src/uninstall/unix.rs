// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What Linux and FreeBSD hold: install.sh's copy, `.deb`, `.rpm` and FreeBSD packages, systemd and rc.d services.

use std::path::{Path, PathBuf};

use super::{
    Env, Group, Os, Plan, Step, action_item,
    data::{data_dir_from_command, plan_data_folder, plan_settings_files, plan_settings_folder},
    empty_folder_item, exists, file_item, is_dir,
    shared::{homes, plan_program_folder, stays_in_home},
};

const NAME: &str = "wittymediaserver";
const SERVICE_USER: &str = "wms";

/// The package manager that installed this, and the commands that take it out: `(tool, purge, remove)`.
fn package_tool(e: &Env) -> Option<(&'static str, Vec<&'static str>, Vec<&'static str>)> {
    if e.os == Os::FreeBsd {
        if e.sys.run("pkg", &["info", "-e", NAME]).is_ok() {
            let rm = vec!["pkg", "delete", "-y", NAME];
            return Some(("pkg", rm.clone(), rm));
        }
        return None;
    }
    if e.sys.run("dpkg-query", &["-W", "-f=${Status}", NAME]).is_ok() {
        return Some(("deb", vec!["apt-get", "purge", "-y", NAME], vec!["apt-get", "remove", "-y", NAME]));
    }
    if e.sys.run("rpm", &["-q", NAME]).is_ok() {
        let rm = if e.sys.run("dnf", &["--version"]).is_ok() {
            vec!["dnf", "remove", "-y", NAME]
        } else {
            vec!["rpm", "-e", NAME]
        };
        return Some(("rpm", rm.clone(), rm));
    }
    None
}

/// The program folder in a service's `ExecStart` line, for a copy put there by install.sh, which can be anywhere.
fn exec_prefix(unit: &str) -> Option<String> {
    let rest = unit.lines().map(str::trim).find_map(|l| l.strip_prefix("ExecStart="))?;
    let exe = rest.split(' ').next().unwrap_or("");
    let dir = Path::new(exe).parent()?.to_string_lossy().replace('\\', "/");
    let dir = dir.strip_suffix("/bin").unwrap_or(&dir).to_owned();
    (!matches!(dir.as_str(), "" | "/" | "/usr" | "/usr/local")).then_some(dir)
}

/// What FreeBSD's rc.d script says about the data folder: `wittymediaserver_data:=<folder>}`.
fn rc_data(script: &str) -> Option<String> {
    let rest = &script[script.find("wittymediaserver_data:=")? + "wittymediaserver_data:=".len()..];
    let value: String = rest.chars().take_while(|c| *c != '}' && !c.is_whitespace()).collect();
    (!value.is_empty()).then_some(value)
}

/// What FreeBSD's rc.d script says about the program folder: the folder before `/bin/wittymediaserver serve`.
fn rc_program(script: &str) -> Option<String> {
    let end = script.find("/bin/wittymediaserver serve")?;
    let before = &script[..end];
    let start = before.rfind(char::is_whitespace)? + 1;
    let folder = &before[start..];
    folder.starts_with('/').then(|| folder.to_owned())
}

/// What a person's own account holds on Linux and BSD.
fn plan_home(e: &Env, pl: &mut Plan, h: &Path) {
    let other = h != e.home;
    if other && (!stays_in_home(h, &h.join(".config")) || !stays_in_home(h, &h.join(".local").join("share"))) {
        pl.keep(
            h.to_string_lossy(),
            "something in it leads out of it, so nothing was removed from it as an administrator",
        );
        return;
    }
    let desktop = "wittymediaserver.desktop";
    let autostart = h.join(".config").join("autostart").join(desktop);
    if exists(&autostart) {
        pl.add(file_item("start at sign-in", &autostart, Group::Program, other));
    }
    let menu = h.join(".local").join("share").join("applications").join(desktop);
    if exists(&menu) {
        pl.add(file_item("menu entry", &menu, Group::Program, other));
    }
    let data = h.join(".local").join("share").join(NAME);
    if !other || stays_in_home(h, &data) {
        plan_data_folder(e, pl, &data, true, other);
    } else {
        pl.keep(
            data.to_string_lossy(),
            "it leads out of this person's folder, so it wasn't removed as an administrator",
        );
    }
    if other {
        return; // someone else's choice of these folders is in their own environment, out of reach
    }
    // Your own account may keep them somewhere else, as the system's rules allow. They only count when they're full
    // paths: the same rules say anything else is to be ignored.
    let absolute = |name: &str| Some(PathBuf::from(e.var(name))).filter(|p| p.is_absolute());
    let settings = absolute("XDG_CONFIG_HOME").unwrap_or_else(|| h.join(".config")).join(NAME);
    plan_settings_folder(e, pl, &settings);
    plan_settings_files(pl, &settings);
    if let Some(d) = absolute("XDG_DATA_HOME") {
        plan_data_folder(e, pl, &d.join(NAME), true, false);
        let p = d.join("applications").join(desktop);
        if exists(&p) {
            pl.add(file_item("menu entry", &p, Group::Program, false));
        }
    }
    if let Some(d) = absolute("XDG_CONFIG_HOME") {
        let p = d.join("autostart").join(desktop);
        if exists(&p) {
            pl.add(file_item("start at sign-in", &p, Group::Program, false));
        }
    }
}

/// Plans a Linux or FreeBSD machine.
pub(crate) fn plan(e: &Env, pl: &mut Plan) {
    let unit = "wittymediaserver.service";
    let etc_unit = e.p(&format!("/etc/systemd/system/{unit}"));
    let systemd = exists(&e.p("/run/systemd/system"))
        || exists(&etc_unit)
        || exists(&e.p(&format!("/usr/lib/systemd/system/{unit}")))
        || exists(&e.p(&format!("/lib/systemd/system/{unit}")));

    let tool = package_tool(e);
    if let Some((tool, purge, remove)) = &tool {
        // The package takes out its own files, service and user. Asked to remove data, it purges; otherwise it leaves
        // them for next time.
        let (sys, remove_now) = (e.sys.clone(), remove.clone());
        pl.add(action_item(&format!("package ({tool})"), NAME, Group::Program, true, Step::Installer, move || {
            sys.run(remove_now[0], &remove_now[1..]).map(|_| ())
        }));
        let (sys, purge, remove) = (e.sys.clone(), purge.clone(), remove.clone());
        pl.add(action_item(
            &format!("package settings ({tool})"),
            NAME,
            Group::Data,
            true,
            Step::EmptyFolders,
            move || {
                if purge[1] == remove[1] {
                    return Ok(());
                }
                sys.run(purge[0], &purge[1..]).map(|_| ())
            },
        ));
    }

    // Settings beside the service: what an upgrade wrote, and what `systemctl edit` wrote. Each is listed by name,
    // and only .conf files, which are all systemd reads here. A folder with anything else in it stays.
    let drop_ins = e.p(&format!("/etc/systemd/system/{unit}.d"));
    let mut confs: Vec<PathBuf> = std::fs::read_dir(&drop_ins)
        .into_iter()
        .flatten()
        .flatten()
        .map(|d| d.path())
        .filter(|p| p.extension().is_some_and(|x| x == "conf"))
        .collect();
    confs.sort();
    if !confs.is_empty() {
        for conf in &confs {
            if let Some(d) = std::fs::read_to_string(conf).ok().and_then(|t| data_dir_from_command(&t)) {
                plan_data_folder(e, pl, &e.p(&d), false, true);
            }
            pl.add(file_item("service setting", conf, Group::Program, true));
        }
        pl.add(empty_folder_item(&drop_ins, Group::Program, true));
    }
    if systemd && exists(&etc_unit) {
        if let Ok(text) = std::fs::read_to_string(&etc_unit) {
            if let Some(d) = data_dir_from_command(&text) {
                plan_data_folder(e, pl, &e.p(&d), false, true);
            }
            if let Some(prefix) = exec_prefix(&text) {
                plan_program_folder(e, pl, &e.p(&prefix), true);
            }
        }
        let sys = e.sys.clone();
        pl.add(action_item("service", unit, Group::Program, true, Step::Stop, move || {
            sys.run("systemctl", &["disable", "--now", unit]).map(|_| ())
        }));
        let (sys, file) = (e.sys.clone(), etc_unit.clone());
        pl.add(action_item("service", etc_unit.to_string_lossy(), Group::Program, true, Step::Files, move || {
            match std::fs::remove_file(&file) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
            let _ = sys.run("systemctl", &["daemon-reload"]);
            Ok(())
        }));
    }
    let rc = e.p(&format!("/usr/local/etc/rc.d/{NAME}"));
    if exists(&rc) {
        if let Ok(script) = std::fs::read_to_string(&rc) {
            if let Some(d) = rc_data(&script) {
                plan_data_folder(e, pl, &e.p(&d), false, true);
            }
            if let (Some(folder), None) = (rc_program(&script), &tool) {
                plan_program_folder(e, pl, &e.p(&folder), true);
            }
        }
        let sys = e.sys.clone();
        pl.add(action_item("service", NAME, Group::Program, true, Step::Stop, move || {
            let _ = sys.run("service", &[NAME, "onestop"]);
            Ok(())
        }));
        if tool.is_none() {
            pl.add(file_item("service", &rc, Group::Program, true));
            // install.sh makes this if no package has yet. Only ever goes when empty.
            if let Some(parent) = rc.parent() {
                pl.add(empty_folder_item(parent, Group::Program, true));
            }
        }
        for suffix in ["_enable", "_user", "_listen", "_data"] {
            let name = format!("{NAME}{suffix}");
            if let Ok(out) = e.sys.run("sysrc", &["-qn", &name]) {
                if out.trim().is_empty() {
                    continue;
                }
                if suffix == "_data" {
                    plan_data_folder(e, pl, &e.p(out.trim()), false, true);
                }
                let sys = e.sys.clone();
                let key = name.clone();
                pl.add(action_item("service setting in rc.conf", name, Group::Program, true, Step::Files, move || {
                    sys.run("sysrc", &["-x", &key]).map(|_| ())
                }));
            }
        }
        let pid = e.p(&format!("/var/run/{NAME}.pid"));
        if exists(&pid) {
            pl.add(file_item("service's process file", &pid, Group::Program, true));
        }
    }

    // install.sh's places. A package's own files are the package's to remove.
    plan_program_folder(e, pl, &e.p(&format!("/opt/{NAME}")), true);
    if tool.is_none()
        && let Some(root) = &e.self_root
    {
        plan_program_folder(e, pl, root, false);
    }
    for p in ["/usr/local/share/applications/wittymediaserver.desktop".to_owned(), format!("/usr/local/bin/{NAME}")] {
        let q = e.p(&p);
        if exists(&q) {
            pl.add(file_item("program file", &q, Group::Program, true));
        }
    }
    if tool.is_none() {
        let q = e.p("/usr/share/applications/wittymediaserver.desktop");
        if exists(&q) {
            pl.add(file_item("menu entry", &q, Group::Program, true));
        }
    }

    // Data.
    let from_env = e.var("WITTY_DATA_DIR");
    if !from_env.is_empty() {
        plan_data_folder(e, pl, Path::new(&from_env), false, false);
    }
    plan_data_folder(e, pl, &e.p(&format!("/var/lib/{NAME}")), true, true);
    plan_data_folder(e, pl, &e.p(&format!("/var/db/{NAME}")), true, true);
    for etc in [format!("/etc/{NAME}"), format!("/usr/local/etc/{NAME}")] {
        let d = e.p(&etc);
        if is_dir(&d) {
            let conf = d.join("config.toml");
            if exists(&conf) {
                pl.add(file_item("settings file", &conf, Group::Data, true));
            }
            pl.add(empty_folder_item(&d, Group::Data, true));
        }
    }
    let base = e.p(if e.os == Os::FreeBsd { "/usr/home" } else { "/home" });
    for h in homes(e, &base) {
        plan_home(e, pl, &h);
    }

    // The service's own account, when nothing of its can be left behind.
    if e.sys.run("id", &[SERVICE_USER]).is_ok() && tool.as_ref().is_none_or(|t| t.0 != "deb") {
        let sys = e.sys.clone();
        pl.add(action_item("service account", SERVICE_USER, Group::Data, true, Step::EmptyFolders, move || {
            if sys.run("userdel", &[SERVICE_USER]).is_err() {
                return sys.run("pw", &["userdel", SERVICE_USER]).map(|_| ());
            }
            Ok(())
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_line_names_its_program_folder() {
        assert_eq!(
            exec_prefix("[Service]\nExecStart=/opt/wms/bin/wittymediaserver serve\n").as_deref(),
            Some("/opt/wms")
        );
        assert_eq!(exec_prefix("ExecStart=/usr/local/bin/wittymediaserver").as_deref(), None);
        assert_eq!(exec_prefix("User=x").as_deref(), None);
    }

    #[test]
    fn an_rc_script_names_its_folders() {
        let script = ": ${wittymediaserver_data:=/var/db/wms}\ncommand=\"/opt/wms/bin/wittymediaserver serve\"";
        assert_eq!(rc_data(script).as_deref(), Some("/var/db/wms"));
        assert_eq!(rc_program("daemon -p x /opt/wms/bin/wittymediaserver serve").as_deref(), Some("/opt/wms"));
    }
}
