// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where a server from before 0.10 kept its data, and the port it answered on. Installed over one, this server starts in
//! that folder and on that port, so that setup finds the old data and can offer to bring it in. The old files are only
//! read, and nothing else here knows them.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::{Environment, location::user_config_file};

/// The old database's file name: a folder that has it holds an earlier server's data.
pub const OLD_DATABASE: &str = "wms.db";
/// The old config file's name.
const OLD_CONFIG: &str = "wms.json";
/// The old pointer's name, beside the user's old config file.
const OLD_POINTER: &str = "data-location.json";
/// The old settings file, in the data folder or beside the program. Of it only the port counts.
const OLD_SETTINGS: &str = "settings.ini";
/// More than any of these files ever held.
const MOST: u64 = 64 << 10;

/// Whether `dir` holds an earlier server's data.
pub fn is_old_data(dir: &Path) -> bool {
    dir.join(OLD_DATABASE).is_file()
}

fn text(path: &Path) -> Option<String> {
    let small = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MOST);
    small.then(|| std::fs::read_to_string(path).ok()).flatten()
}

fn json(path: &Path) -> Option<Value> {
    serde_json::from_str(&text(path)?).ok()
}

/// A folder named in an old file, which may be given from where that file is.
fn folder(file: &Path, key: &str) -> Option<PathBuf> {
    let named = json(file)?.get(key)?.as_str().filter(|s| !s.is_empty()).map(PathBuf::from)?;
    Some(if named.is_absolute() { named } else { file.parent()?.join(named) })
}

/// The old config files, strongest first: the one a variable names, beside the program, the user's, the system's.
fn configs(env: &Environment) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = env.path("WMS_CONFIG").into_iter().collect();
    all.push(env.program_dir.join(OLD_CONFIG));
    all.extend(user_config_file(env).map(|p| p.with_file_name(OLD_CONFIG)));
    if cfg!(unix) && !cfg!(target_os = "macos") {
        all.push(PathBuf::from("/etc/wittymediaserver").join(OLD_CONFIG));
    }
    all
}

/// The data folder of an earlier server, where someone had chosen one that this server wouldn't look in by itself, and
/// the file that says so. A folder on a drive that isn't connected counts too, and the start says so: it must not become
/// a new, empty server.
pub fn chosen_data_dir(env: &Environment) -> Option<(PathBuf, PathBuf)> {
    if let Some(dir) = old_variable(env) {
        return Some((dir, PathBuf::new()));
    }
    let named = |file: PathBuf| Some((folder(&file, "dataDir")?, file));
    let config = configs(env).into_iter().find(|p| p.is_file());
    let portable = |file: PathBuf| {
        let beside = file.parent()?.join("data");
        let says = file.parent() == Some(&env.program_dir) || json(&file)?.get("portable")?.as_bool()?;
        says.then_some((beside, file))
    };
    let found = config
        .and_then(|file| named(file.clone()).or_else(|| portable(file)))
        .or_else(|| named(user_config_file(env)?.with_file_name(OLD_POINTER)))?;
    (in_use(&found.0) || !found.0.is_dir()).then_some(found)
}

/// Whether `dir` holds an earlier server's data, or did when this server started in it: the old files can go once
/// they've been brought in, and the folder and port stay.
fn in_use(dir: &Path) -> bool {
    is_old_data(dir) || dir.join("server.db").is_file()
}

/// The folder `WMS_DATA_DIR` names, when an earlier server's data is in it: a service or a container that was set up for
/// one still says so.
pub fn old_variable(env: &Environment) -> Option<PathBuf> {
    env.path("WMS_DATA_DIR").filter(|dir| dir.is_absolute() && in_use(dir))
}

/// The address the earlier server in `data` answered on, when it wasn't the usual one: its variable, its config file, or
/// the port in its settings.
pub fn listen(env: &Environment, data: &Path) -> Option<String> {
    if !in_use(data) {
        return None;
    }
    env.var("WMS_LISTEN")
        .or_else(|| {
            let config = configs(env).into_iter().find(|p| p.is_file())?;
            Some(json(&config)?.get("listen")?.as_str().filter(|l| !l.is_empty())?.to_owned())
        })
        .or_else(|| {
            let ports = [data, &env.program_dir].map(|dir| text(&dir.join(OLD_SETTINGS)).and_then(|t| port_in(&t)));
            Some(format!(":{}", ports.into_iter().flatten().next()?))
        })
        // One that can't be read must not keep the server from starting.
        .filter(|l| crate::parse_listen(l).is_ok_and(|a| a.port() != 0))
}

/// The `port = 8096` in the old settings file, whose comments start with `;` or `#`.
fn port_in(text: &str) -> Option<u16> {
    text.trim_start_matches('\u{feff}').lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        let value = value.split([';', '#']).next()?.trim().trim_matches('"');
        key.trim().eq_ignore_ascii_case("port").then(|| value.parse().ok().filter(|p| *p > 0))?
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, DataFrom, Options, location::default_data_dir};

    fn env(dir: &Path) -> Environment {
        let mut env = Environment::empty(dir.join("program"));
        env.home = Some(dir.join("home"));
        env.vars.insert("APPDATA".into(), dir.join("home/AppData/Roaming").into());
        env.vars.insert("LOCALAPPDATA".into(), dir.join("home/AppData/Local").into());
        env
    }

    fn put(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        std::fs::write(path, text).expect("written");
    }

    fn escaped(path: &Path) -> String {
        path.display().to_string().replace('\\', "\\\\")
    }

    #[test]
    fn a_folder_chosen_in_the_old_servers_setup_is_found() {
        let dir = tempfile::tempdir().expect("folder");
        let (env, chosen) = (env(dir.path()), dir.path().join("Documents/WittyMediaServer"));
        put(&chosen.join(OLD_DATABASE), "old");
        let pointer = user_config_file(&env).expect("a place").with_file_name(OLD_POINTER);
        put(&pointer, &format!("{{\"dataDir\": \"{}\", \"choice\": \"documents\"}}", escaped(&chosen)));
        assert_eq!(default_data_dir(&env).expect("found"), (chosen.clone(), DataFrom::Pointer));

        // On a drive that isn't there, the start stops instead of making an empty server elsewhere.
        std::fs::rename(&chosen, dir.path().join("away")).expect("moved");
        let stopped = default_data_dir(&env).expect_err("stopped").to_string();
        assert!(stopped.contains("Documents") && stopped.contains(OLD_POINTER), "{stopped}");

        // A folder with nothing old in it isn't anyone's data.
        std::fs::create_dir_all(&chosen).expect("made");
        assert_eq!(default_data_dir(&env).expect("the usual").1, DataFrom::Default);
    }

    #[test]
    fn a_new_server_that_is_already_in_use_stays_where_it_is() {
        let dir = tempfile::tempdir().expect("folder");
        let env = env(dir.path());
        let usual = crate::platform_data_dir(&env).expect("a folder");
        put(&usual.join("server.db"), "new");
        put(&env.program_dir.join(OLD_CONFIG), "{}");
        put(&env.program_dir.join("data").join(OLD_DATABASE), "old");
        assert_eq!(default_data_dir(&env).expect("the usual"), (usual, DataFrom::Default));
    }

    #[test]
    fn a_portable_copy_keeps_its_folder_and_port() {
        let dir = tempfile::tempdir().expect("folder");
        let env = env(dir.path());
        put(&env.program_dir.join(OLD_CONFIG), "{\"listen\": \"127.0.0.1:8123\"}");
        put(&env.program_dir.join("data").join(OLD_DATABASE), "old");
        let c = Config::load_in(Options::default(), &env).expect("loads");
        assert_eq!((c.data_dir, c.listen.to_string()), (env.program_dir.join("data"), "127.0.0.1:8123".into()));
    }

    #[test]
    fn the_port_stays_until_one_is_chosen_here() {
        let dir = tempfile::tempdir().expect("folder");
        let env = env(dir.path());
        let data = dir.path().join("data");
        let load = |env: &Environment| {
            Config::load_in(Options { data_dir: Some(data.clone()), ..Options::default() }, env)
                .expect("loads")
                .listen
                .port()
        };
        put(&data.join(OLD_SETTINGS), "\u{feff}; the port\r\n[server]\r\nport = 8096 ; changed\r\n");
        assert_eq!(load(&env), 9797, "without old data the file is anyone's");
        put(&data.join(OLD_DATABASE), "old");
        assert_eq!(load(&env), 8096);
        assert_eq!(load(&env.clone().with("WMS_LISTEN", ":8200")), 8200);
        assert_eq!(load(&env.clone().with("WMS_LISTEN", "nonsense")), 9797, "it never keeps the server from starting");
        std::fs::rename(data.join(OLD_DATABASE), data.join("server.db")).expect("moved");
        assert_eq!(load(&env), 8096, "the old database can go once it was brought in");
        put(&data.join(crate::FILE_NAME), "listen = \":8300\"\n");
        assert_eq!(load(&env.with("WMS_LISTEN", ":8200")), 8300, "what was chosen here wins");
    }

    #[test]
    fn a_containers_own_folder_and_port_come_after_what_a_person_set() {
        let dir = tempfile::tempdir().expect("folder");
        let (image, theirs) = (dir.path().join("config"), dir.path().join("theirs"));
        std::fs::create_dir_all(&image).expect("made");
        put(&theirs.join(OLD_DATABASE), "old");
        let mut env =
            env(dir.path()).with("WITTY_DOCKER", "1").with("WITTY_LISTEN", ":9797").with("WMS_LISTEN", ":8096");
        env.vars.insert("WITTY_DATA_DIR".into(), image.clone().into());
        env.vars.insert("WMS_DATA_DIR".into(), theirs.clone().into());
        let options = || Options { data_dir: Some(image.clone()), listen: Some(":9797".into()), ..Options::default() };
        let c = Config::load_in(options(), &env).expect("loads");
        assert_eq!((c.data_dir, c.listen.port()), (theirs, 8096));
        put(&image.join("server.db"), "new");
        let c = Config::load_in(options(), &env).expect("loads");
        assert_eq!((c.data_dir, c.listen.port()), (image, 8096), "a server already in use stays in its folder");
    }
}
