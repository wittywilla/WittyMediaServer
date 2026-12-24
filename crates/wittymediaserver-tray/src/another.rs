// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Opening the app while a server already has the data folder: the question what to do, and getting a second server's
//! folder ready. What is asked and what follows are plain functions; only the dialogs belong to the system.

use std::{
    ffi::OsString,
    io,
    net::{IpAddr, SocketAddr, TcpListener},
    path::{Path, PathBuf},
};

use wms_instance::{Instance, Running, datahome};

use crate::desktop;

/// The first port tried for a second server.
pub const FIRST_PORT: u16 = 9798;
/// What names a folder or an address of the first server, which a second one must not take over.
pub const FIRST_SERVERS: [&str; 7] = [
    "WITTY_CONFIG",
    "WITTY_DATA_DIR",
    "WITTY_LISTEN",
    "WITTY_CACHE_DIR",
    "WITTY_METADATA_DIR",
    "WITTY_TRANSCODE_DIR",
    "WITTY_LOG_DIR",
];
/// How often a person can go back and forth before the question gives up.
const ROUNDS: usize = 20;

const RUNNING: &str = "WittyMediaServer is already running";
const ANOTHER: &str = "Start another server";

/// What the person chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// Open the one that is running.
    Open,
    /// Start a second one, in its own folder and on its own port.
    Another {
        /// Its data folder.
        folder: PathBuf,
        /// Its port.
        port: u16,
    },
    /// Neither.
    Exit,
}

/// What the question needs of the system. Tests answer for it.
pub trait Desk {
    /// Shows a question and returns the button chosen, or `None` when it was closed.
    fn ask(&mut self, title: &str, text: &str, buttons: &[&str]) -> Option<usize>;
    /// Has the person choose a folder.
    fn pick(&mut self) -> Option<PathBuf>;
    /// A free port for the second server.
    fn port(&mut self) -> Option<u16>;
    /// Whether a server is using a folder.
    fn in_use(&mut self, folder: &Path) -> bool;
}

/// Asks what to do about the server running on `dir`. Closing the first question means [`Choice::Exit`]; Back, and
/// closing the second, return to the first.
pub fn decide(desk: &mut impl Desk, running: &Running, dir: &Path) -> Choice {
    let text = match wms_instance::probe::started(running) {
        Some(at) => {
            let at = at.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%-d %B, %H:%M").to_string();
            format!("It's at {} and has been running since {at}.", running.url)
        }
        None => format!("It's at {}.", running.url),
    };
    for _ in 0..ROUNDS {
        match desk.ask(RUNNING, &text, &["Open WittyMediaServer", "Start another server…", "Exit"]) {
            Some(0) => return Choice::Open,
            Some(1) => {
                if let Some(choice) = another(desk, dir) {
                    return choice;
                }
            }
            _ => return Choice::Exit,
        }
    }
    Choice::Exit
}

/// The second question. `None` is Back.
fn another(desk: &mut impl Desk, dir: &Path) -> Option<Choice> {
    let Some(port) = desk.port() else {
        let none = format!(
            "No free port was found from {FIRST_PORT} up. Close something that uses one, or start the server by hand with --listen."
        );
        desk.ask(ANOTHER, &none, &["OK"]);
        return None;
    };
    let mut folder = suggest(dir, |f| desk.in_use(f));
    for _ in 0..ROUNDS {
        let text = format!(
            "A second server needs its own data folder: its own libraries, accounts and settings. Two servers on one folder would damage its database, so that isn't offered.\n\nFolder: {}\nPort: {port}\n\nIt starts as a new server, with its own setup in the browser.",
            folder.display()
        );
        match desk.ask(ANOTHER, &text, &["Start it", "Choose another folder…", "Back"]) {
            Some(0) => return Some(Choice::Another { folder, port }),
            Some(1) => {
                let Some(picked) = desk.pick() else { continue };
                if datahome::same(&picked, dir) || desk.in_use(&picked) {
                    let taken = "A server is already using that folder. Choose another one: each server needs its own.";
                    desk.ask(ANOTHER, taken, &["OK"]);
                    continue;
                }
                folder = picked;
            }
            _ => return None,
        }
    }
    None
}

/// The folder offered for a second server: beside the first, named after it, and with no server on it.
fn suggest(dir: &Path, mut in_use: impl FnMut(&Path) -> bool) -> PathBuf {
    let named = |end: &str| {
        let mut name = dir.file_name().map_or_else(|| "WittyMediaServer".into(), OsString::from);
        name.push(end);
        dir.with_file_name(name)
    };
    (2..100).map(|n| named(&format!("-{n}"))).find(|f| !in_use(f)).unwrap_or_else(|| named("-new"))
}

/// A port from `from` up that nothing on `ip` uses, other than `skip`.
pub fn free_port(ip: IpAddr, from: u16, skip: u16) -> Option<u16> {
    (from..from.saturating_add(100)).filter(|p| *p != skip).find(|p| TcpListener::bind((ip, *p)).is_ok())
}

/// Makes the second server's folder, with a config file of its own, and returns that file. A folder that has one keeps
/// what it says other than the address: it was a server's before.
pub fn prepare(folder: &Path, listen: SocketAddr) -> io::Result<PathBuf> {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "kebab-case")]
    struct Own<'a> {
        listen: String,
        data_dir: &'a Path,
        log_dir: PathBuf,
    }
    std::fs::create_dir_all(folder)?;
    let folder = std::path::absolute(folder)?;
    let file = folder.join(wms_config::FILE_NAME);
    if !file.exists() {
        let own = Own { listen: listen.to_string(), data_dir: &folder, log_dir: folder.join("logs") };
        std::fs::write(&file, toml::to_string(&own).map_err(io::Error::other)?)?;
    }
    Ok(file)
}

/// The question in the system's own dialogs.
#[derive(Debug)]
pub struct Dialogs {
    /// The address the first server was to have.
    pub listen: SocketAddr,
}

impl Desk for Dialogs {
    fn ask(&mut self, title: &str, text: &str, buttons: &[&str]) -> Option<usize> {
        desktop::ask(title, text, buttons).ok().flatten()
    }

    fn pick(&mut self) -> Option<PathBuf> {
        desktop::pick_folder("A data folder for the second server").ok()
    }

    fn port(&mut self) -> Option<u16> {
        free_port(self.listen.ip(), FIRST_PORT, self.listen.port())
    }

    fn in_use(&mut self, folder: &Path) -> bool {
        Instance::held(folder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers from a list, and keeps what was asked.
    #[derive(Default)]
    struct Person {
        answers: Vec<Option<usize>>,
        picks: Vec<Option<PathBuf>>,
        port: Option<u16>,
        used: Vec<PathBuf>,
        asked: Vec<String>,
    }

    impl Desk for Person {
        fn ask(&mut self, _: &str, text: &str, _: &[&str]) -> Option<usize> {
            self.asked.push(text.into());
            if self.answers.is_empty() { None } else { self.answers.remove(0) }
        }
        fn pick(&mut self) -> Option<PathBuf> {
            self.picks.remove(0)
        }
        fn port(&mut self) -> Option<u16> {
            self.port
        }
        fn in_use(&mut self, folder: &Path) -> bool {
            self.used.iter().any(|u| u == folder)
        }
    }

    fn running() -> Running {
        Running { url: "http://localhost:9797".into(), answering: true, ..Running::default() }
    }

    fn person(answers: &[Option<usize>]) -> Person {
        Person { answers: answers.to_vec(), port: Some(9798), ..Person::default() }
    }

    #[test]
    fn the_running_server_is_opened_or_left() {
        let dir = Path::new("/data/wms");
        let mut p = person(&[Some(0)]);
        assert_eq!(decide(&mut p, &running(), dir), Choice::Open);
        assert_eq!(p.asked, ["It's at http://localhost:9797."]);
        assert_eq!(decide(&mut person(&[Some(2)]), &running(), dir), Choice::Exit);
        assert_eq!(decide(&mut person(&[None]), &running(), dir), Choice::Exit, "closed");
        // Back returns to the first question, and going round forever ends.
        assert_eq!(decide(&mut person(&[Some(1), Some(2), Some(0)]), &running(), dir), Choice::Open);
        let mut forever = person(&[Some(1), Some(2)].repeat(100));
        assert_eq!(decide(&mut forever, &running(), dir), Choice::Exit);
        assert_eq!(forever.asked.len(), 2 * ROUNDS);
    }

    #[test]
    fn a_second_server_gets_a_folder_no_server_uses() {
        let dir = Path::new("/data/wms");
        let mut p = person(&[Some(1), Some(0)]);
        p.used = vec!["/data/wms-2".into()];
        let expected = Choice::Another { folder: "/data/wms-3".into(), port: 9798 };
        assert_eq!(decide(&mut p, &running(), dir), expected);
        // The first server's folder and one in use are refused; closing the picker changes nothing.
        let mut p = person(&[Some(1), Some(1), Some(0), Some(1), Some(0), Some(1), Some(1), Some(0)]);
        p.used = vec!["/used".into()];
        p.picks = vec![Some(dir.into()), Some("/used".into()), None, Some("/mine".into())];
        assert_eq!(decide(&mut p, &running(), dir), Choice::Another { folder: "/mine".into(), port: 9798 });
        assert_eq!(p.asked.iter().filter(|t| t.contains("already using that folder")).count(), 2);
        // With no port there is no second server, and the first question comes back.
        let mut p = Person { port: None, ..person(&[Some(1), Some(0), Some(0)]) };
        assert_eq!(decide(&mut p, &running(), dir), Choice::Open);
    }

    #[test]
    fn a_used_port_is_passed_over() {
        let ip = IpAddr::from([127, 0, 0, 1]);
        let taken = TcpListener::bind((ip, 0)).unwrap();
        let port = taken.local_addr().unwrap().port().min(65_000);
        let free = free_port(ip, port, port).unwrap();
        assert!(free > port);
        assert_ne!(free_port(ip, free, free), Some(free));
    }

    #[test]
    fn the_second_servers_own_config_is_one_the_server_reads() {
        let parent = tempfile::tempdir().unwrap();
        let folder = parent.path().join("second");
        let file = prepare(&folder, "127.0.0.1:9798".parse().unwrap()).unwrap();
        let options = wms_config::Options { config: Some(file.clone()), ..Default::default() };
        let config = wms_config::Config::load(options).unwrap();
        assert_eq!(config.listen.port(), 9798);
        assert!(datahome::same(&config.data_dir, &folder));
        assert!(config.log_dir.starts_with(&config.data_dir));
        // One that's there is kept.
        std::fs::write(&file, "listen = \"127.0.0.1:9900\"\n").unwrap();
        prepare(&folder, "127.0.0.1:9798".parse().unwrap()).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("9900"));
    }
}
