// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What macOS holds: the app, launchd, the installer's record, and each account's Library folders.

use std::path::Path;

use super::{
    Env, Group, Plan, Step, action_item,
    data::{plan_data_folder, plan_settings_folder},
    exists, file_item,
    shared::{homes, stays_in_home},
};

const LABEL: &str = "com.wittywilla.wittymediaserver";
const APP: &str = "WittyMediaServer.app";
const UNINSTALLER: &str = "Uninstall WittyMediaServer.app";
const NAME: &str = "wittymediaserver";

/// What a person's account holds.
fn plan_home(e: &Env, pl: &mut Plan, h: &Path) {
    let other = h != e.home;
    let agent = h.join("Library").join("LaunchAgents").join(format!("{LABEL}.tray.plist"));
    if exists(&agent) {
        let (sys, file) = (e.sys.clone(), agent.clone());
        pl.add(action_item(
            "start at sign-in",
            agent.to_string_lossy(),
            Group::Program,
            other,
            Step::Stop,
            move || {
                let _ = sys.run("launchctl", &["unload", &file.to_string_lossy()]);
                std::fs::remove_file(&file).map_err(|e| e.to_string())
            },
        ));
    }
    let support = h.join("Library").join("Application Support").join("WittyMediaServer");
    if other && !stays_in_home(h, &support) {
        pl.keep(
            h.to_string_lossy(),
            "something in it leads out of it, so nothing was removed from it as an administrator",
        );
        return;
    }
    if !other {
        plan_settings_folder(e, pl, &support);
    }
    plan_data_folder(e, pl, &support, true, other);
    for rel in [
        format!("Library/Caches/{LABEL}"),
        format!("Library/Preferences/{LABEL}.plist"),
        format!("Library/Saved Application State/{LABEL}.savedState"),
        "Library/Logs/WittyMediaServer".to_owned(),
        format!("Library/HTTPStorages/{LABEL}"),
        format!("Library/WebKit/{LABEL}"),
    ] {
        let p = h.join(rel);
        if exists(&p) && (!other || stays_in_home(h, &p)) {
            pl.add(file_item("app cache or preference", &p, Group::Data, other));
        }
    }
}

/// Plans a Mac.
pub(crate) fn plan(e: &Env, pl: &mut Plan) {
    let daemon = e.p(&format!("/Library/LaunchDaemons/{LABEL}.plist"));
    if exists(&daemon) {
        if let Some(d) = std::fs::read_to_string(&daemon).ok().and_then(|t| launchd_data_dir(&t)) {
            plan_data_folder(e, pl, &e.p(&d), false, true);
        }
        let (sys, file) = (e.sys.clone(), daemon.clone());
        pl.add(action_item("service", daemon.to_string_lossy(), Group::Program, true, Step::Stop, move || {
            let _ = sys.run("launchctl", &["bootout", "system", &file.to_string_lossy()]);
            std::fs::remove_file(&file).map_err(|e| e.to_string())
        }));
    }
    for name in [APP, UNINSTALLER] {
        let p = e.p(&format!("/Applications/{name}"));
        if exists(&p) {
            if name == APP {
                let (sys, dir) = (e.sys.clone(), p.clone());
                pl.add(action_item(
                    "running program",
                    p.to_string_lossy(),
                    Group::Program,
                    false,
                    Step::Stop,
                    move || {
                        sys.stop_programs_in(&dir);
                        Ok(())
                    },
                ));
            }
            pl.add(file_item("app", &p, Group::Program, true));
        }
    }
    let command = e.p(&format!("/usr/local/bin/{NAME}"));
    if exists(&command) {
        pl.add(file_item("command", &command, Group::Program, true));
    }

    if let Ok(out) = e.sys.run("pkgutil", &[&format!("--pkgs={LABEL}.*")])
        && !out.trim().is_empty()
    {
        let sys = e.sys.clone();
        let packages: Vec<String> = out.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect();
        pl.add(action_item("installer record", LABEL, Group::Program, true, Step::Files, move || {
            let mut last = Ok(());
            for pkg in &packages {
                if let Err(e) = sys.run("pkgutil", &["--forget", pkg]) {
                    last = Err(e);
                }
            }
            last
        }));
    }

    let from_env = e.var("WITTY_DATA_DIR");
    if !from_env.is_empty() {
        plan_data_folder(e, pl, Path::new(&from_env), false, false);
    }
    plan_data_folder(e, pl, &e.p("/Library/Application Support/WittyMediaServer"), true, true);
    plan_data_folder(e, pl, &e.p(&format!("/var/lib/{NAME}")), true, true);
    for h in homes(e, &e.p("/Users")) {
        if h.file_name().is_none_or(|n| n != "Shared") {
            plan_home(e, pl, &h);
        }
    }
}

/// Reads `WITTY_DATA_DIR` out of a launchd property list. The installer writes it as XML text, so `&` there is
/// `&amp;`.
pub(crate) fn launchd_data_dir(plist: &str) -> Option<String> {
    let key = "<key>WITTY_DATA_DIR</key>";
    let rest = &plist[plist.find(key)? + key.len()..];
    let start = rest.find("<string>")? + "<string>".len();
    let end = rest.find("</string>")?;
    if end < start {
        return None;
    }
    let text = &rest[start..end];
    Some(
        text.replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launchd_text_is_read_as_xml() {
        let plist = "<dict><key>WITTY_DATA_DIR</key>\n<string>/Volumes/A &amp; B/data</string></dict>";
        assert_eq!(launchd_data_dir(plist).as_deref(), Some("/Volumes/A & B/data"));
        assert_eq!(launchd_data_dir("<dict></dict>"), None);
    }
}
