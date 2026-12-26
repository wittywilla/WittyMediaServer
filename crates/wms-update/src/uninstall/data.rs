// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server keeps in its data folder, and what of it is ours to remove.

use std::path::{Path, PathBuf};

use super::{DataFacts, Env, Group, Plan, empty_folder_item, exists, file_item, inside, is_dir, size_of};

/// Everything the server creates at the top of its data folder, and only what is on this list is removed. Add a name
/// here when the server starts using a new one at the top.
pub const DATA_ENTRIES: &[(&str, &str)] = &[
    ("server.db", "library, accounts and settings"),
    ("server.db-wal", "library, accounts and settings"),
    ("server.db-shm", "library, accounts and settings"),
    ("server.lock", "what keeps a second server off this folder"),
    ("instance.lock", "what keeps a second server off this folder"),
    ("tray.lock", "what keeps the app from opening twice"),
    ("instance.pid", "which program is the running server"),
    ("run", "how the last runs went"),
    ("running", "a mark that the server is running"),
    ("statistics.json", "how busy the server was"),
    ("low-drives.json", "which drives were nearly full"),
    ("weekly-letter", "when the last weekly letters went out"),
    ("config.toml", "the server's settings file"),
    ("config.toml.part", "the server's settings file"),
    ("data-location.toml", "where the data folder is"),
    ("cache", "artwork and other caches"),
    ("transcode", "temporary video"),
    ("logs", "logs"),
    ("service.log", "what the service printed"),
    ("crash", "crash reports"),
    ("diagnostics", "saved diagnostic reports"),
    ("certs", "HTTPS certificates"),
    ("branding", "your server's logo"),
    ("channel-logos", "TV channel logos"),
    ("clone-guides", "TV guides read for cloning a station"),
    ("bumpers", "TV bumpers"),
    ("read-aloud", "books read aloud"),
    ("separator", "the karaoke voice separator"),
    ("modules", "downloaded modules"),
    ("module-data", "what modules keep"),
    ("module-data-before", "what modules kept before their last update"),
    ("module-cache", "what modules can make again"),
    ("module-events", "what modules are still to hear"),
    ("module-native", "programs unpacked for modules"),
    ("module-pictures", "pictures modules made"),
    ("module-stores", "what the module stores offer"),
    ("module-tmp", "modules' temporary files"),
    ("media-extras", "lyrics, canvases and other extras you added"),
    ("themes", "themes"),
    ("metadata", "text files for fixing titles by hand"),
    ("setup-code.txt", "the code for setting up from another network"),
    ("update-withdrawn.json", "which releases were withdrawn"),
    ("restore-staged", "a backup on its way back"),
    ("restore-request.json", "a waiting restore"),
    ("restore-result.json", "the last restore's result"),
    ("repair-request.json", "a waiting repair"),
    ("repair-result.json", "the last repair's result"),
    ("reset-request.json", "a waiting reset"),
    ("reset-result.json", "the last reset's result"),
    ("instance.json", "where the running server is"),
    ("from-go", "a copy of an earlier server's data that was being brought over"),
    ("README.txt", "what each folder is for"),
    ("move-request.json", "a waiting move to another folder"),
    ("move-result.json", "the last move's result"),
    ("moved-from.json", "where the data was moved from"),
    ("MOVED.txt", "a note saying where the data went"),
    (".wms-moving", "a move that didn't finish"),
];

/// Recorded TV is media, and has its own question.
pub(crate) const RECORDINGS_ENTRY: &str = "recordings";
/// The folders of the libraries modules made. What is in them may be the only copy there is, so it always stays.
pub(crate) const LIBRARIES_ENTRY: &str = "library-storage";
/// Backups are the copy someone keeps for when everything else has gone, and have their own question.
pub(crate) const BACKUPS_ENTRY: &str = "backups";

/// What a data folder's entry is, when it is ours.
fn data_entry(name: &str) -> Option<&'static str> {
    if let Some((_, what)) = DATA_ENTRIES.iter().find(|(n, _)| *n == name) {
        return Some(what);
    }
    if name.starts_with("before-reset-") {
        return Some("a copy kept by an earlier reset");
    }
    if name.starts_with("repair-stage-") {
        return Some("a repair that didn't finish");
    }
    None
}

/// The single files at the top of a data folder that the server made.
fn ours_among(dir: &Path) -> Vec<PathBuf> {
    let files = DATA_ENTRIES.iter().map(|(name, _)| dir.join(name));
    files.filter(|f| std::fs::symlink_metadata(f).is_ok_and(|m| m.is_file())).collect()
}

/// Adds what's ours in a data folder. `named` says the folder is called what the server calls it: any other folder
/// must hold a database to be taken for one.
pub(crate) fn plan_data_folder(e: &Env, pl: &mut Plan, dir: &Path, named: bool, admin: bool) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let has_db = exists(&dir.join("server.db"));
    if !named && !has_db {
        return;
    }
    if !pl.first(dir) {
        return;
    }
    let mut facts = DataFacts::default();
    if has_db {
        match (e.libraries)(dir) {
            Ok(f) => facts = f,
            Err(_) => pl.keep(
                "Your library folders",
                format!(
                    "the database in {} couldn't be read, so check nothing of yours was kept in that folder",
                    dir.display()
                ),
            ),
        }
    }
    for c in &facts.chosen {
        pl.keep(c.name.clone(), c.reason.clone());
    }
    note_chosen_log_folder(pl, dir);
    let holds_library =
        |p: &Path| facts.libraries.iter().find(|l| inside(Path::new(l), p) || inside(p, Path::new(l))).cloned();
    let mut names: Vec<_> = entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for name in names {
        let p = dir.join(&name);
        if let Some(l) = holds_library(&p) {
            pl.keep(p.to_string_lossy(), format!("your library {l} is in it"));
            continue;
        }
        if name == RECORDINGS_ENTRY || name == BACKUPS_ENTRY {
            if size_of(&p) == 0 {
                pl.add(file_item("folder", &p, Group::Data, admin));
            } else if name == RECORDINGS_ENTRY {
                pl.add(file_item("recorded TV", &p, Group::Recordings, admin));
            } else {
                pl.add(file_item("backups", &p, Group::Backups, admin));
            }
            continue;
        }
        if name == LIBRARIES_ENTRY {
            if size_of(&p) == 0 {
                pl.add(file_item("folder", &p, Group::Data, admin));
            } else {
                pl.keep(p.to_string_lossy(), "the files of libraries your modules made are in it");
            }
            continue;
        }
        match data_entry(&name) {
            Some(what) => pl.add(file_item(what, &p, Group::Data, admin)),
            None => pl.keep(p.to_string_lossy(), "it wasn't made by WittyMediaServer"),
        }
    }
    // The server writes a few files as it stops, which is after this list was made. They go just before the folder.
    let mut folder = empty_folder_item(dir, Group::Data, admin);
    let (late, look, empty, gone) = (dir.to_path_buf(), dir.to_path_buf(), folder.remove, folder.gone);
    folder.remove = Box::new(move || {
        for file in ours_among(&late) {
            std::fs::remove_file(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        }
        empty()
    });
    folder.gone = Some(Box::new(move || ours_among(&look).is_empty() && gone.as_ref().is_some_and(|g| g())));
    pl.add(folder);
}

/// The folder a person's own settings are in (`config.toml`, and `data-location.toml`, which Settings writes): the data
/// folder either names is found and cleared like the usual one, and then the two files themselves. Only for the person
/// running this: what someone else's file names isn't followed as an administrator.
pub(crate) fn plan_settings_folder(e: &Env, pl: &mut Plan, dir: &Path) {
    for name in SETTINGS_FILES {
        let Ok(text) = std::fs::read_to_string(dir.join(name)) else { continue };
        let named = text.parse::<toml::Table>().ok();
        let named = named.as_ref().and_then(|t| t.get("data-dir")).and_then(|v| v.as_str()).map(Path::new);
        if let Some(folder) = named.filter(|f| f.is_absolute()) {
            plan_data_folder(e, pl, folder, false, false);
        }
    }
}

/// Adds the files of a settings folder that isn't a data folder too, and the folder once it's empty.
pub(crate) fn plan_settings_files(pl: &mut Plan, dir: &Path) {
    let files: Vec<_> = SETTINGS_FILES.iter().map(|n| dir.join(n)).filter(|p| exists(p)).collect();
    if files.is_empty() || !pl.first(dir) {
        return;
    }
    for file in files {
        pl.add(file_item("the server's settings file", &file, Group::Data, false));
    }
    pl.add(empty_folder_item(dir, Group::Data, false));
}

const SETTINGS_FILES: [&str; 2] = ["data-location.toml", "config.toml"];

/// A log folder chosen in `config.toml` outside the data folder is the person's: it's reported and left.
fn note_chosen_log_folder(pl: &mut Plan, dir: &Path) {
    let Ok(text) = std::fs::read_to_string(dir.join("config.toml")) else { return };
    let Ok(value) = text.parse::<toml::Table>() else { return };
    let Some(log_dir) = value.get("log-dir").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) else { return };
    let path: PathBuf = if Path::new(log_dir).is_absolute() { log_dir.into() } else { dir.join(log_dir) };
    if is_dir(&path) && !inside(&path, dir) {
        pl.keep(path.to_string_lossy(), "you chose it as a log folder: delete it yourself if you no longer want it");
    }
}

/// Finds a data folder in a service's command line or unit file: `--data <folder>`, `--data=<folder>` or
/// `WITTY_DATA_DIR=<folder>`.
pub(crate) fn data_dir_from_command(text: &str) -> Option<String> {
    let markers = ["-data ", "-data=", "WITTY_DATA_DIR="];
    let (at, len) = markers.iter().filter_map(|m| text.find(m).map(|i| (i, m.len()))).min()?;
    let rest = &text[at + len..];
    let value = if let Some(quoted) = rest.strip_prefix('"') {
        quoted.split('"').next().unwrap_or("")
    } else {
        rest.split_whitespace().next().unwrap_or("").trim_matches(['"', '\''])
    };
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Purging a .deb removes by name, so it has to know every name the uninstaller does.
    #[test]
    fn the_packages_purge_removes_every_name_the_server_makes() {
        let script = include_str!("../../../../packaging/linux/scripts/postremove.sh");
        let words: Vec<&str> = script.split([' ', '\n', ';', '\\']).collect();
        for (name, _) in DATA_ENTRIES {
            assert!(words.contains(name), "packaging/linux/scripts/postremove.sh doesn't remove {name}");
        }
    }

    /// The names the server's own code gives to what it keeps in its data folder. A new one that isn't on the list would
    /// stay behind on people's drives.
    #[test]
    fn every_name_the_server_gives_is_on_the_list() {
        let modules = include_str!("../../../wms-modules/src/lib.rs");
        let main = include_str!("../../../wms-server/src/main.rs");
        let named = |text: &str, start: &str| -> Vec<String> {
            text.split(start).skip(1).filter_map(|rest| rest.split('"').next()).map(str::to_owned).collect()
        };
        let mut found = named(modules, "folder.join(\"");
        found.extend(named(main, "config.data_dir.join(\""));
        for file in [
            include_str!("../../../wms-server/src/commands/drives.rs"),
            include_str!("../../../wms-server/src/commands/weekly.rs"),
        ] {
            found.extend(named(file, "const KEPT: &str = \""));
        }
        found.extend(named(include_str!("../../../wms-log/src/crash.rs"), "const MARKER: &str = \""));
        assert!(found.len() > 12, "{found:?}");
        for name in found {
            assert!(data_entry(&name).is_some(), "DATA_ENTRIES doesn't have {name}");
        }
    }

    #[test]
    fn a_data_folder_is_found_in_a_command() {
        assert_eq!(
            data_dir_from_command("ExecStart=/opt/x/bin/wittymediaserver --data /srv/wms --listen :1").as_deref(),
            Some("/srv/wms")
        );
        assert_eq!(
            data_dir_from_command(r#"BINARY_PATH_NAME : "C:\a b\x.exe" --data "D:\My Data" serve"#).as_deref(),
            Some(r"D:\My Data")
        );
        assert_eq!(data_dir_from_command("Environment=WITTY_DATA_DIR=/var/x").as_deref(), Some("/var/x"));
        assert_eq!(data_dir_from_command("--data=/a/b").as_deref(), Some("/a/b"));
        assert_eq!(data_dir_from_command("nothing here"), None);
    }
}
