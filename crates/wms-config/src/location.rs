// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where the config file and the data folder are when nothing names them.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Environment, Error, before};

/// The name of the config file.
pub const FILE_NAME: &str = "config.toml";
/// The name of the small file that says where the data folder is. It sits beside the user's config file, which is read
/// before anything opens the data.
pub const POINTER_NAME: &str = "data-location.toml";
/// The database's file name: a folder that has it holds a server's data.
const DATABASE: &str = "server.db";

/// Where the data folder came from. Only a folder from the pointer, the install folder or the default can be moved from
/// Settings: the others were set by hand, and are changed where they were set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataFrom {
    /// `--data`.
    Flag,
    /// `WITTY_DATA_DIR`.
    Env,
    /// `data-dir` in the config file.
    Config,
    /// A config file beside the program, or `portable = true`: the folder `data` beside the program.
    Portable,
    /// Chosen in setup or Settings: the pointer file, or an earlier server's.
    Pointer,
    /// A data folder with a database in it, in the install folder, found without a pointer.
    Install,
    /// `/config` in a container.
    Container,
    /// A package's service folder, for the administrator.
    Service,
    /// The system's own folder: nothing was chosen.
    Default,
}

/// Where setup or Settings put the data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Choice {
    /// In the user's Documents folder.
    Documents,
    /// In the install folder.
    Install,
    /// A folder the person picked.
    Custom,
}

/// What the pointer file holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Pointer {
    /// The data folder, as a full path.
    pub data_dir: PathBuf,
    /// Which of the choices it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<Choice>,
    /// When it was written, in seconds since 1970.
    #[serde(default)]
    pub at: u64,
}

/// The user's config file: `%APPDATA%\WittyMediaServer\config.toml` on Windows, `~/Library/Application
/// Support/WittyMediaServer/config.toml` on a Mac, `$XDG_CONFIG_HOME` (or `~/.config`)`/wittymediaserver/config.toml`
/// elsewhere. None when the system has no home.
pub fn user_config_file(env: &Environment) -> Option<PathBuf> {
    let folder = if cfg!(windows) {
        env.path("APPDATA")?.join("WittyMediaServer")
    } else if cfg!(target_os = "macos") {
        env.home.clone()?.join("Library/Application Support/WittyMediaServer")
    } else {
        match env.path("XDG_CONFIG_HOME") {
            Some(base) => base.join("wittymediaserver"),
            None => env.home.clone()?.join(".config/wittymediaserver"),
        }
    };
    Some(folder.join(FILE_NAME))
}

/// The config files to look for, strongest first, after the one that was asked for: beside the program (which makes
/// the server portable), the user's, then the system's. The flag says whether finding it makes the server portable.
pub fn search_order(env: &Environment) -> Vec<(PathBuf, bool)> {
    let mut found = vec![(env.program_dir.join(FILE_NAME), true)];
    found.extend(user_config_file(env).map(|p| (p, false)));
    if cfg!(target_os = "freebsd") {
        found.push((PathBuf::from("/usr/local/etc/wittymediaserver").join(FILE_NAME), false));
    }
    if cfg!(unix) && !cfg!(target_os = "macos") {
        found.push((PathBuf::from("/etc/wittymediaserver").join(FILE_NAME), false));
    }
    found
}

/// The system's own data folder: `%LOCALAPPDATA%\WittyMediaServer`, `~/Library/Application Support/WittyMediaServer`,
/// `$XDG_DATA_HOME/wittymediaserver` or `~/.local/share/wittymediaserver`.
pub fn platform_data_dir(env: &Environment) -> Option<PathBuf> {
    if cfg!(windows) {
        Some(env.path("LOCALAPPDATA")?.join("WittyMediaServer"))
    } else if cfg!(target_os = "macos") {
        Some(env.home.clone()?.join("Library/Application Support/WittyMediaServer"))
    } else {
        let base = env.path("XDG_DATA_HOME").or_else(|| Some(env.home.clone()?.join(".local/share")))?;
        Some(base.join("wittymediaserver"))
    }
}

/// The data folder in the install folder.
pub fn install_data_dir(env: &Environment) -> PathBuf {
    env.program_dir.join("data")
}

/// The data folder when no flag, variable or config file names one, and where it came from. In order: `/config` in a
/// container and a package's service folder for the administrator, which stay as they were; the pointer setup or
/// Settings wrote; a data folder with a database in the install folder; the system's own folder.
///
/// A pointer to a folder that isn't there is an error: a drive that isn't connected must not quietly become a new,
/// empty server.
pub fn default_data_dir(env: &Environment) -> Result<(PathBuf, DataFrom), Error> {
    if env.config_volume {
        return Ok((PathBuf::from("/config"), DataFrom::Container));
    }
    if let (true, Some(dir)) = (env.root && env.packaged, &env.service_dir) {
        return Ok((dir.clone(), DataFrom::Service));
    }
    if let Some(pointer) = read_pointer(env)? {
        if !pointer.data_dir.is_dir() {
            return Err(Error::PointerFolder {
                folder: pointer.data_dir,
                pointer: pointer_file(env).unwrap_or_default(),
            });
        }
        return Ok((pointer.data_dir, DataFrom::Pointer));
    }
    let install = install_data_dir(env);
    if install.join(DATABASE).is_file() {
        return Ok((install, DataFrom::Install));
    }
    let usual = platform_data_dir(env);
    let in_use = usual.as_ref().is_some_and(|d| d.join(DATABASE).is_file());
    if let Some((dir, said_by)) = before::chosen_data_dir(env).filter(|(d, _)| !in_use && Some(d) != usual.as_ref()) {
        if !dir.is_dir() {
            return Err(Error::PointerFolder { folder: dir, pointer: said_by });
        }
        let from = if dir == install { DataFrom::Install } else { DataFrom::Pointer };
        return Ok((dir, from));
    }
    usual.map(|d| (d, DataFrom::Default)).ok_or(Error::NoDataDir)
}

/// Where the pointer is: `WITTY_POINTER_FILE` if it's set, else beside the user's config file.
pub fn pointer_file(env: &Environment) -> Option<PathBuf> {
    env.path("WITTY_POINTER_FILE").or_else(|| Some(user_config_file(env)?.with_file_name(POINTER_NAME)))
}

/// Reads the pointer. A missing file is `None`.
pub fn read_pointer(env: &Environment) -> Result<Option<Pointer>, Error> {
    let Some(file) = pointer_file(env) else { return Ok(None) };
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(Error::Read { path: file, source }),
    };
    if text.len() > 64 << 10 {
        return Err(Error::Parse { path: file, message: "It is far too large to be a pointer.".into() });
    }
    let mut pointer: Pointer =
        toml::from_str(&text).map_err(|e| Error::Parse { path: file.clone(), message: e.to_string() })?;
    if !pointer.data_dir.is_absolute() {
        return Err(Error::Parse { path: file, message: "The data folder in it must be a full path.".into() });
    }
    pointer.data_dir = clean(&pointer.data_dir);
    Ok(Some(pointer))
}

/// Saves the pointer, all at once: a half-written one would lose the data folder.
pub fn write_pointer(env: &Environment, mut pointer: Pointer) -> Result<(), Error> {
    let file = pointer_file(env).ok_or(Error::NoDataDir)?;
    if !pointer.data_dir.is_absolute() {
        return Err(Error::Parse { path: file, message: "The data folder must be a full path.".into() });
    }
    pointer.data_dir = clean(&pointer.data_dir);
    if pointer.at == 0 {
        pointer.at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    }
    let text = toml::to_string(&pointer).map_err(|e| Error::Parse { path: file.clone(), message: e.to_string() })?;
    let write = |file: &Path| -> std::io::Result<()> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let part = file.with_extension("toml.part");
        std::fs::write(&part, text)?;
        std::fs::rename(&part, file)
    };
    write(&file).map_err(|source| Error::Read { path: file, source })
}

/// The user's Documents folder, where the system says it is: the folder in `user-dirs.dirs` on Linux, OneDrive's on
/// Windows when it keeps Documents there. `WITTY_DOCUMENTS_DIR` stands in for it. None when there's no home.
pub fn documents_dir(env: &Environment) -> Option<PathBuf> {
    if let Some(dir) = env.path("WITTY_DOCUMENTS_DIR") {
        return Some(dir);
    }
    let home = env.home.clone()?;
    if cfg!(windows) {
        let one_drive = ["OneDrive", "OneDriveConsumer"].iter().find_map(|v| env.path(v));
        if let Some(docs) = one_drive.map(|d| d.join("Documents")).filter(|d| d.is_dir()) {
            return Some(docs);
        }
    } else if !cfg!(target_os = "macos") {
        let config = env.path("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        if let Some(dir) =
            std::fs::read_to_string(config.join("user-dirs.dirs")).ok().and_then(|text| xdg_documents(&text, &home))
        {
            return Some(dir);
        }
    }
    Some(home.join("Documents"))
}

/// WittyMediaServer's folder in the user's Documents: the "documents" choice.
pub fn documents_data_dir(env: &Environment) -> Option<PathBuf> {
    Some(documents_dir(env)?.join("WittyMediaServer"))
}

/// Reads `XDG_DOCUMENTS_DIR` from the text of `user-dirs.dirs`, as the desktop's own file manager does. A desktop with
/// no Documents of its own points it at the home folder, which is no folder to put ours in.
fn xdg_documents(text: &str, home: &Path) -> Option<PathBuf> {
    let value = text.lines().find_map(|l| l.trim().strip_prefix("XDG_DOCUMENTS_DIR="))?;
    let value = value.trim_matches('"').replacen("$HOME", &home.to_string_lossy(), 1);
    let dir = clean(Path::new(&value));
    (dir.is_absolute() && dir != clean(home)).then_some(dir)
}

/// The program that keeps `path` in the cloud, when it's in a folder one looks after: a database there is copied while it
/// is being written, which can damage it.
pub fn synced_by(env: &Environment, path: &Path) -> Option<&'static str> {
    let path = clean(path);
    let fold = |p: &Path| {
        if cfg!(any(windows, target_os = "macos")) {
            PathBuf::from(p.to_string_lossy().to_lowercase())
        } else {
            p.into()
        }
    };
    let under = |root: &Path| fold(&path).starts_with(fold(&clean(root)));
    // OneDrive says where it is, on Windows: Documents can be inside it.
    if ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].iter().filter_map(|v| env.path(v)).any(|d| under(&d)) {
        return Some("OneDrive");
    }
    if let Some(home) = env.home.as_ref().filter(|_| cfg!(target_os = "macos")) {
        let cloud = home.join("Library/Mobile Documents");
        // With Desktop and Documents in iCloud, the Documents folder also shows up inside iCloud Drive.
        let documents = under(&home.join("Documents")) && cloud.join("com~apple~CloudDocs/Documents").is_dir();
        if documents || under(&cloud) {
            return Some("iCloud Drive");
        }
        if under(&home.join("Library/CloudStorage")) {
            return Some("a cloud storage program");
        }
    }
    // Otherwise by the names these programs give their own folders, "OneDrive - Contoso" and "Dropbox (Personal)" too.
    path.components().find_map(|part| {
        let Component::Normal(name) = part else { return None };
        let name = name.to_string_lossy().to_lowercase();
        let own = name.split(" - ").next().unwrap_or(&name).split(" (").next().unwrap_or(&name);
        Some(match own {
            "onedrive" => "OneDrive",
            "dropbox" => "Dropbox",
            "google drive" | "googledrive" | "my drive" => "Google Drive",
            "icloud drive" | "iclouddrive" => "iCloud Drive",
            "nextcloud" => "Nextcloud",
            "owncloud" => "ownCloud",
            "pclouddrive" | "pcloud drive" => "pCloud",
            "box sync" => "Box",
            "megasync" => "MEGA",
            "seafile" => "Seafile",
            "tresorit" => "Tresorit",
            _ => return None,
        })
    })
}

/// A path with `.` and `..` taken out, without asking the disk.
pub(crate) fn clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other),
        }
    }
    if out.as_os_str().is_empty() { PathBuf::from(".") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(dir: &Path) -> Environment {
        let mut env = Environment::empty(dir.join("program"));
        env.home = Some(dir.join("home"));
        // Windows keeps its folders in variables, not under the home folder alone.
        env.vars.insert("APPDATA".into(), dir.join("home/AppData/Roaming").into());
        env.vars.insert("LOCALAPPDATA".into(), dir.join("home/AppData/Local").into());
        env.vars.insert("WITTY_POINTER_FILE".into(), dir.join("pointer.toml").into());
        env
    }

    #[test]
    fn nothing_chosen_is_the_systems_folder() {
        let dir = tempfile::tempdir().expect("folder");
        let (data, from) = default_data_dir(&env(dir.path())).expect("a folder");
        assert_eq!(from, DataFrom::Default);
        assert!(data.starts_with(dir.path().join("home")), "{data:?}");
    }

    #[test]
    fn the_pointer_wins_and_a_missing_folder_stops_the_start() {
        let dir = tempfile::tempdir().expect("folder");
        let env = env(dir.path());
        let target = dir.path().join("drive");
        write_pointer(&env, Pointer { data_dir: target.clone(), choice: Some(Choice::Custom), at: 0 }).expect("saved");
        let read = read_pointer(&env).expect("read").expect("there");
        assert_eq!((read.data_dir.clone(), read.choice), (target.clone(), Some(Choice::Custom)));
        assert!(read.at > 0);
        let stopped = default_data_dir(&env).expect_err("the drive isn't there").to_string();
        assert!(stopped.contains("drive") && stopped.contains("pointer.toml"), "{stopped}");
        std::fs::create_dir(&target).expect("folder");
        assert_eq!(default_data_dir(&env).expect("a folder"), (target, DataFrom::Pointer));
    }

    #[test]
    fn a_pointer_must_be_a_full_path() {
        let dir = tempfile::tempdir().expect("folder");
        let env = env(dir.path());
        std::fs::write(dir.path().join("pointer.toml"), "data-dir = \"here\"").expect("write");
        assert!(read_pointer(&env).is_err());
        assert!(write_pointer(&env, Pointer { data_dir: "here".into(), choice: None, at: 1 }).is_err());
    }

    #[test]
    fn a_container_and_the_install_folder() {
        let dir = tempfile::tempdir().expect("folder");
        let mut env = env(dir.path());
        std::fs::create_dir_all(dir.path().join("program/data")).expect("folder");
        std::fs::write(dir.path().join("program/data").join(DATABASE), "").expect("db");
        assert_eq!(default_data_dir(&env).expect("a folder").1, DataFrom::Install);
        env.config_volume = true;
        assert_eq!(default_data_dir(&env).expect("a folder"), (PathBuf::from("/config"), DataFrom::Container));
    }

    #[test]
    fn documents_come_from_the_variable_or_the_desktop() {
        let dir = tempfile::tempdir().expect("folder");
        let env = env(dir.path());
        assert_eq!(documents_dir(&env.clone().with("WITTY_DOCUMENTS_DIR", "/d")), Some(PathBuf::from("/d")));
        let home = dir.path().join("me");
        let text = "# x\nXDG_DOCUMENTS_DIR=\"$HOME/Papers\"\n";
        assert_eq!(xdg_documents(text, &home), Some(home.join("Papers")));
        assert_eq!(xdg_documents("XDG_DOCUMENTS_DIR=\"$HOME/\"", &home), None);
        assert_eq!(xdg_documents("nothing", &home), None);
        assert_eq!(
            documents_data_dir(&env.with("WITTY_DOCUMENTS_DIR", "/d")),
            Some(PathBuf::from("/d/WittyMediaServer"))
        );
    }

    #[test]
    fn the_search_starts_beside_the_program() {
        let env = Environment::empty("/p");
        let order = search_order(&env);
        assert_eq!(order[0], (PathBuf::from("/p").join(FILE_NAME), true));
    }
}
