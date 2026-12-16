// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server has to know before it starts: flags, environment variables and `config.toml`.
//!
//! The strongest wins: a flag, then a variable, then the file, then the default. Everything that can be decided
//! later is a setting in the database instead.

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
};

use serde::Deserialize;

/// The address used when nothing says otherwise: every network card, on port 9797.
pub const DEFAULT_LISTEN: &str = "[::]:9797";

/// Flags and variables. Each is optional here, so that the file can fill it in.
#[derive(Debug, Default, clap::Args)]
pub struct Options {
    /// The config file. Without it, config.toml in the data folder is used if it's there.
    #[arg(long, env = "WITTY_CONFIG", value_name = "FILE")]
    pub config: Option<PathBuf>,
    /// The server's own folder: its database, logs and everything it makes.
    #[arg(long = "data", env = "WITTY_DATA_DIR", value_name = "FOLDER")]
    pub data_dir: Option<PathBuf>,
    /// The address and port to answer on, such as 127.0.0.1:9797.
    #[arg(long, env = "WITTY_LISTEN", value_name = "ADDRESS")]
    pub listen: Option<String>,
    /// Where log files go. Default: logs in the data folder.
    #[arg(long, env = "WITTY_LOG_DIR", value_name = "FOLDER")]
    pub log_dir: Option<PathBuf>,
    /// How much to log: error, warn, info, debug, or a filter such as info,wms_http=debug.
    #[arg(long = "log", env = "WITTY_LOG", value_name = "LEVEL")]
    pub log_level: Option<String>,
}

/// `config.toml`. A name it doesn't know stops the server, so that a typo is never quietly ignored.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct File {
    listen: Option<String>,
    log_dir: Option<PathBuf>,
    log_level: Option<String>,
}

/// Everything decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The address to answer on.
    pub listen: SocketAddr,
    /// The server's own folder.
    pub data_dir: PathBuf,
    /// Where log files go.
    pub log_dir: PathBuf,
    /// What to log.
    pub log_level: String,
    /// What set the address.
    pub set_by: SetBy,
    /// The config file: the one that was asked for, or config.toml in the data folder, whether it's there or not.
    pub file: PathBuf,
}

/// What set the address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetBy {
    /// Nothing did.
    Default,
    /// The config file.
    File,
    /// A flag or a variable. They outrank the file, so the settings can't change it.
    Command,
}

/// Why the server can't start with what it was given.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The config file couldn't be read.
    #[error("The config file {path} couldn't be read: {source}")]
    Read {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
    /// The config file is wrong.
    #[error("The config file {path} has a mistake:\n{message}")]
    Parse {
        /// The file.
        path: PathBuf,
        /// What and where.
        message: String,
    },
    /// The address is wrong.
    #[error("`{0}` isn't an address and port, such as 0.0.0.0:9797 or [::]:9797.")]
    Listen(String),
    /// There's nowhere to keep data.
    #[error("There's no usual place for data on this system. Name a folder with --data.")]
    NoDataDir,
    /// The current folder is gone.
    #[error("The folder {path} couldn't be worked out: {source}")]
    Folder {
        /// What was given.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
}

impl Config {
    /// Puts together the options, the file and the defaults.
    pub fn load(options: Options) -> Result<Config, Error> {
        let data_dir = absolute(options.data_dir.or_else(default_data_dir).ok_or(Error::NoDataDir)?)?;
        // A file that was asked for has to exist. The one in the data folder doesn't.
        let (path, asked) = match options.config {
            Some(path) => (absolute(path)?, true),
            None => (data_dir.join("config.toml"), false),
        };
        let file = match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str::<File>(&text)
                .map_err(|e| Error::Parse { path: path.clone(), message: e.to_string() })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !asked => File::default(),
            Err(source) => return Err(Error::Read { path, source }),
        };

        let set_by = match (&options.listen, &file.listen) {
            (Some(_), _) => SetBy::Command,
            (None, Some(_)) => SetBy::File,
            (None, None) => SetBy::Default,
        };
        let listen = options.listen.or(file.listen).unwrap_or_else(|| DEFAULT_LISTEN.into());
        let listen = listen.parse().map_err(|_| Error::Listen(listen))?;
        let log_dir = match (options.log_dir, file.log_dir) {
            (Some(dir), _) => absolute(dir)?,
            // A path in the file is relative to the file, not to wherever the server was started.
            (None, Some(dir)) => path.parent().unwrap_or(Path::new("")).join(dir),
            (None, None) => data_dir.join("logs"),
        };
        let log_level = options.log_level.or(file.log_level).unwrap_or_else(|| "info".into());
        Ok(Config { listen, data_dir, log_dir, log_level, set_by, file: path })
    }
}

/// The ports browsers refuse to open a page on, from the Fetch standard's list of bad ports.
const BAD_PORTS: [u16; 81] = [
    1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101, 102, 103, 104, 109, 110,
    111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427, 465, 512, 513, 514, 515, 526, 530, 531, 532,
    540, 548, 554, 556, 563, 587, 601, 636, 989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061,
    6000, 6566, 6665, 6666, 6667, 6668, 6669, 6679, 6697,
];

/// Why the server can't answer on a port.
#[derive(Debug, thiserror::Error)]
pub enum PortProblem {
    /// Port 0, which means "any".
    #[error("There's no port 0. Choose one from 1 to 65535.")]
    Zero,
    /// One browsers won't open a page on.
    #[error("Browsers refuse that port. Choose another, such as 9797 or one from 1024 up.")]
    Refused,
    /// Something else answers there.
    #[error("That port is in use: something else on this computer answers there. Choose another.")]
    InUse,
    /// The system keeps it for its administrator.
    #[error(
        "This computer keeps that port for itself. Ports below 1024 usually need the administrator. Choose one from 1024 up."
    )]
    Kept,
    /// Anything else.
    #[error("The server can't answer on that port: {0}")]
    Other(std::io::Error),
}

impl PortProblem {
    /// A few words for a heading.
    pub fn title(&self) -> &'static str {
        match self {
            PortProblem::Zero => "There's no port 0",
            PortProblem::Refused => "Browsers refuse that port",
            PortProblem::InUse => "That port is in use",
            PortProblem::Kept => "This computer keeps that port for itself",
            PortProblem::Other(_) => "The server can't answer on that port",
        }
    }
}

/// Whether the server could answer on `port`, at `address`'s address: one browsers open, and free now.
pub fn check_port(address: SocketAddr, port: u16) -> Result<(), PortProblem> {
    if port == 0 {
        return Err(PortProblem::Zero);
    }
    if BAD_PORTS.contains(&port) {
        return Err(PortProblem::Refused);
    }
    match std::net::TcpListener::bind(SocketAddr::new(address.ip(), port)) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => Err(PortProblem::InUse),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Err(PortProblem::Kept),
        Err(e) => Err(PortProblem::Other(e)),
    }
}

/// Puts a port in the config file, for the next start, on the address it had. The rest of the file stays as it was,
/// comments too. It's written whole, then moved into place, so it's never left half written.
pub fn save_port(file: &Path, address: SocketAddr, port: u16) -> std::io::Result<()> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let line = format!("listen = \"{}\"", SocketAddr::new(address.ip(), port));
    let is_listen =
        |l: &str| l.trim_start().strip_prefix("listen").is_some_and(|rest| rest.trim_start().starts_with('='));
    let mut lines: Vec<&str> = text.lines().collect();
    match lines.iter().position(|l| is_listen(l)) {
        Some(i) => lines[i] = &line,
        // First, before any table, where a key at the top of the file has to be.
        None => lines.insert(0, &line),
    }
    let mut out = lines.join("\n");
    out.push('\n');
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = file.with_extension("toml.part");
    std::fs::write(&part, out)?;
    std::fs::rename(&part, file)
}

fn absolute(path: PathBuf) -> Result<PathBuf, Error> {
    std::path::absolute(&path).map_err(|source| Error::Folder { path, source })
}

/// The system's usual place for a program's data.
fn default_data_dir() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        Some(var("LOCALAPPDATA")?.join("WittyMediaServer"))
    } else if cfg!(target_os = "macos") {
        Some(var("HOME")?.join("Library/Application Support/WittyMediaServer"))
    } else {
        let base = var("XDG_DATA_HOME").or_else(|| Some(var("HOME")?.join(".local/share")))?;
        Some(base.join("wittymediaserver"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(dir: &Path) -> Options {
        Options { data_dir: Some(dir.into()), ..Options::default() }
    }

    #[test]
    fn defaults_need_no_file() {
        let dir = tempfile::tempdir().expect("folder");
        let config = Config::load(options(dir.path())).expect("config");
        assert_eq!(config.listen.port(), 9797);
        assert_eq!(config.log_dir, config.data_dir.join("logs"));
        assert_eq!(config.log_level, "info");
    }

    #[test]
    fn a_flag_beats_the_file() {
        let dir = tempfile::tempdir().expect("folder");
        std::fs::write(
            dir.path().join("config.toml"),
            "listen = \"127.0.0.1:1\"\nlog-level = \"debug\"\nlog-dir = \"l\"",
        )
        .expect("write");
        let config =
            Config::load(Options { listen: Some("127.0.0.1:2".into()), ..options(dir.path()) }).expect("config");
        assert_eq!(config.listen.port(), 2);
        assert_eq!(config.log_level, "debug");
        assert_eq!(config.log_dir, config.data_dir.join("l"));
    }

    #[test]
    fn a_typo_is_refused() {
        let dir = tempfile::tempdir().expect("folder");
        std::fs::write(dir.path().join("config.toml"), "lisen = \"127.0.0.1:1\"").expect("write");
        let error = Config::load(options(dir.path())).expect_err("a typo").to_string();
        assert!(error.contains("lisen"), "{error}");
    }

    #[test]
    fn a_file_that_was_asked_for_has_to_exist() {
        let dir = tempfile::tempdir().expect("folder");
        let missing = Options { config: Some(dir.path().join("no.toml")), ..options(dir.path()) };
        assert!(matches!(Config::load(missing), Err(Error::Read { .. })));
    }

    #[test]
    fn a_saved_port_keeps_the_rest_of_the_file() {
        let dir = tempfile::tempdir().expect("folder");
        let file = dir.path().join("config.toml");
        std::fs::write(&file, "# mine\nlog-level = \"debug\"\nlisten = \"127.0.0.1:1\"\n").expect("write");
        let config = Config::load(options(dir.path())).expect("config");
        assert_eq!((config.set_by, config.file.clone()), (SetBy::File, file.clone()));
        save_port(&file, config.listen, 8100).expect("saved");
        let config = Config::load(options(dir.path())).expect("config");
        assert_eq!(config.listen, "127.0.0.1:8100".parse().expect("address"));
        assert_eq!(config.log_level, "debug");
        assert!(std::fs::read_to_string(&file).expect("read").starts_with("# mine\n"));

        let empty = tempfile::tempdir().expect("folder");
        let config = Config::load(options(empty.path())).expect("config");
        assert_eq!(config.set_by, SetBy::Default);
        save_port(&config.file, config.listen, 8101).expect("saved");
        assert_eq!(Config::load(options(empty.path())).expect("config").listen.port(), 8101);
    }
}
