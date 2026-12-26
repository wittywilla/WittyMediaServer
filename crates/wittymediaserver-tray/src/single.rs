// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the app looks at before anything else, while it has no icon, no window and nothing registered with the system:
//! that it isn't running in the server's place, and that it is the only one for its data folder.

use std::{
    ffi::OsStr,
    fs::{File, TryLockError},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use crate::{
    another::{self, Choice},
    desktop,
    driver::Cli,
};

/// Set for the server this app starts. An app that finds it was started where the server should have been.
pub const STARTED_BY_TRAY: &str = "WITTY_STARTED_BY_TRAY";
/// Set for the app that takes over after an update.
pub const TAKES_OVER: &str = "WITTY_TRAY_TAKES_OVER";
/// The exit code of an app that was started in the server's place.
pub const EXIT_NOT_THE_SERVER: u8 = 4;
/// The file in the data folder that the open app holds.
pub const LOCK_FILE: &str = "tray.lock";

/// How long the app that takes over waits for the one before it to close.
const TAKE_OVER_WAIT: Duration = Duration::from_secs(20);
/// How long a server is given to say where it is.
const FIND: Duration = Duration::from_secs(3);

/// Whether this app was started where the server should have been. It must then end at once.
pub fn in_the_servers_place(mark: Option<&OsStr>) -> bool {
    mark.is_some_and(|m| !m.is_empty())
}

/// Being the one app for a data folder, for as long as this is kept.
#[derive(Debug)]
pub struct Only {
    // Never read: closing it, as the end of the process does, lets the next app in.
    _file: Option<File>,
}

/// Takes the first of `files` that can be made and locked. `None` means another app has it. Where none can be locked
/// (a folder this person can't write in, a drive that knows no locks) the app opens all the same.
fn take(files: &[PathBuf], wait: Duration) -> Option<Only> {
    let deadline = Instant::now() + wait;
    for path in files {
        let Ok(file) = File::options().read(true).write(true).create(true).truncate(false).open(path) else { continue };
        loop {
            match file.try_lock() {
                Ok(()) => return Some(Only { _file: Some(file) }),
                Err(TryLockError::WouldBlock) if Instant::now() >= deadline => return None,
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(200)),
                Err(TryLockError::Error(_)) => break,
            }
        }
    }
    Some(Only { _file: None })
}

/// A file for this person and this data folder, for when the data folder belongs to somebody else.
fn personal(dir: &Path, name: &str) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    dir.hash(&mut h);
    let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join(format!("wittymediaserver-{:016x}-{name}", h.finish()))
}

/// Being the only app for this data folder. `None` means one is open already.
pub fn only(dir: &Path, takes_over: bool) -> Option<Only> {
    let _ = std::fs::create_dir_all(dir);
    let wait = if takes_over { TAKE_OVER_WAIT } else { Duration::ZERO };
    take(&[dir.join(LOCK_FILE), personal(dir, LOCK_FILE)], wait)
}

/// What the app does first. `None` means it must end, and what had to be said has been.
pub fn begin(cli: &Cli) -> Option<Only> {
    let config = cli.config().ok()?;
    let takes_over = std::env::var_os(TAKES_OVER).is_some();
    let only = only(&config.data_dir, takes_over);
    if only.is_none() {
        eprintln!("WittyMediaServer is already open.");
        if !takes_over && !desktop::headless() {
            // One question on the screen at a time, however often the app is opened.
            if let Some(_asking) = take(&[personal(&config.data_dir, "asking.lock")], Duration::ZERO) {
                already_open(cli, &config);
            }
        }
    }
    only
}

/// Opened a second time: the same question as for any server that is running already.
fn already_open(cli: &Cli, config: &wms_config::Config) {
    let running = wms_instance::probe::find(&config.data_dir, FIND);
    if !running.answering {
        let place = if cfg!(target_os = "macos") { "menu bar" } else { "notification area" };
        let text = format!("Its icon is in the {place}. Start and stop the server from there.");
        let _ = desktop::ask("WittyMediaServer is already open", &text, &["OK"]);
        return;
    }
    let mut dialogs = another::Dialogs { listen: config.listen };
    match another::decide(&mut dialogs, &running, &config.data_dir) {
        Choice::Open => {
            let _ = desktop::open_url(&running.url);
        }
        Choice::Another { folder, port } => {
            let exe = std::env::current_exe().ok();
            if let Err(e) = crate::driver::start_another(cli, exe.as_deref(), &folder, port) {
                let text = format!("The second server in {} couldn't be started: {e}", folder.display());
                let _ = desktop::ask("Start another server", &text, &["OK"]);
            }
        }
        Choice::Exit => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_in_the_servers_place_is_told_by_its_environment() {
        assert!(in_the_servers_place(Some("1".as_ref())));
        assert!(!in_the_servers_place(None));
        assert!(!in_the_servers_place(Some("".as_ref())));
    }

    #[test]
    fn one_app_has_a_data_folder_until_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let first = only(dir.path(), false).expect("the first");
        assert!(only(dir.path(), false).is_none(), "a second one");
        let elsewhere = tempfile::tempdir().unwrap();
        assert!(only(elsewhere.path(), false).is_some(), "another folder is another server");
        drop(first);
        assert!(only(dir.path(), false).is_some());
    }

    #[test]
    fn the_app_that_takes_over_waits_for_the_one_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let first = only(dir.path(), false).unwrap();
        let ends = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            drop(first);
        });
        assert!(only(dir.path(), true).is_some());
        ends.join().unwrap();
    }

    #[test]
    fn a_place_that_cannot_be_written_in_does_not_keep_the_app_from_opening() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a file");
        std::fs::write(&file, "").unwrap();
        assert!(take(&[file.join("tray.lock")], Duration::ZERO).is_some());
    }
}
