// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server has to know before it starts: flags, environment variables and `config.toml`.
//!
//! The strongest wins: a flag, then a variable, then the file, then the default. Everything that can be decided
//! later is a setting in the database instead.
//!
//! Every key of the file is a flag (`--kebab-case`) and a variable (`WITTY_SNAKE_CASE`) too, with the same meaning.
//! Paths in the file are taken from the file's own folder; paths on the command line from the folder the server was
//! started in.

pub mod before;
mod check;
mod env;
mod init;
mod location;
mod port;
mod prompt;
mod proxies;
mod started;

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
};

use clap::builder::BoolishValueParser;
use serde::Deserialize;

pub use check::{FileCheck, Mistake, check_file};
pub use env::{Environment, ids, puid_mismatch};
pub use init::{init, starter};
pub use location::{
    Choice, DataFrom, FILE_NAME, POINTER_NAME, Pointer, default_data_dir, documents_data_dir, documents_dir,
    install_data_dir, platform_data_dir, pointer_file, read_pointer, search_order, synced_by, user_config_file,
    write_pointer,
};
pub use port::{InDataError, PortProblem, check_port, save_port, save_port_in_data};
pub use prompt::{PromptError, prompt_password, read_line};
pub use proxies::TrustedProxy;
pub use started::{MachineClass, Started, StartedBy};

/// The address used when nothing says otherwise: every network card, on port 9797.
pub const DEFAULT_LISTEN: &str = "[::]:9797";
/// How many connections can be open at once when nothing says otherwise.
pub const DEFAULT_MAX_CONNECTIONS: u32 = 2048;
/// The fewest connections that make sense: one browser opens this many.
pub const MIN_CONNECTIONS: u32 = 16;

/// Flags and variables. Each is optional here, so that the file can fill it in. The flags work after a command too
/// (`wittymediaserver serve --listen 127.0.0.1:9797`).
///
/// A switch (`--remote-access`) is on by itself; `--remote-access=false` turns it off against the file. A variable
/// takes `1`, `true`, `yes` or `on`, and `0`, `false`, `no` or `off`.
#[derive(Debug, Default, Clone, clap::Args)]
pub struct Options {
    /// The config file. Without it: config.toml beside the program (a portable server), then the user's, then the
    /// system's, then the one in the data folder if it's there.
    #[arg(long, env = "WITTY_CONFIG", value_name = "FILE", global = true)]
    pub config: Option<PathBuf>,
    /// The server's own folder: its database, logs and everything it makes.
    #[arg(long = "data", env = "WITTY_DATA_DIR", value_name = "FOLDER", global = true)]
    pub data_dir: Option<PathBuf>,
    /// The address and port to answer on, such as 127.0.0.1:9797 or :9797.
    #[arg(long, env = "WITTY_LISTEN", value_name = "ADDRESS", global = true)]
    pub listen: Option<String>,
    /// Where log files go. Default: logs in the data folder.
    #[arg(long, env = "WITTY_LOG_DIR", value_name = "FOLDER", global = true)]
    pub log_dir: Option<PathBuf>,
    /// How much to log: error, warn, info, debug, off, or a filter such as info,wms_http=debug.
    #[arg(long = "log", env = "WITTY_LOG", value_name = "LEVEL", global = true)]
    pub log_level: Option<String>,
    /// Where the cache goes. Default: cache in the data folder.
    #[arg(long, env = "WITTY_CACHE_DIR", value_name = "FOLDER", global = true)]
    pub cache_dir: Option<PathBuf>,
    /// Where downloaded and made artwork goes. Default: images in the cache folder.
    #[arg(long, env = "WITTY_METADATA_DIR", value_name = "FOLDER", global = true)]
    pub metadata_dir: Option<PathBuf>,
    /// Where transcoded video goes while it plays. Default: transcode in the data folder.
    #[arg(long, env = "WITTY_TRANSCODE_DIR", value_name = "FOLDER", global = true)]
    pub transcode_dir: Option<PathBuf>,
    /// The ffmpeg program. Default: the one that comes with the server, or the one on the path.
    #[arg(long, env = "WITTY_FFMPEG", value_name = "PROGRAM", global = true)]
    pub ffmpeg: Option<PathBuf>,
    /// The ffprobe program. Default: the one that comes with the server, or the one on the path.
    #[arg(long, env = "WITTY_FFPROBE", value_name = "PROGRAM", global = true)]
    pub ffprobe: Option<PathBuf>,
    /// How many transcodes run at once: 1 or more. Default 4.
    #[arg(long, env = "WITTY_MAX_TRANSCODES", value_name = "NUMBER", allow_negative_numbers = true, global = true)]
    pub max_transcodes: Option<i64>,
    /// How many connections can be open at once, on every port together: 16 or more. Default 2048.
    #[arg(long, env = "WITTY_MAX_CONNECTIONS", value_name = "NUMBER", allow_negative_numbers = true, global = true)]
    pub max_connections: Option<i64>,
    /// The port for private connections away from home (UDP and TCP): 0, or 1024 to 65535. 0 lets the server choose
    /// one when they are first turned on.
    #[arg(long, env = "WITTY_P2P_PORT", value_name = "PORT", allow_negative_numbers = true, global = true)]
    pub p2p_port: Option<i64>,
    /// The address other computers reach this server by, used in links the server makes.
    #[arg(long, env = "WITTY_PUBLIC_URL", value_name = "URL", global = true)]
    pub public_url: Option<String>,
    /// A program that splits a song into its parts for karaoke, with {input} and {output} in its command line.
    #[arg(long, env = "WITTY_STEM_SEPARATOR", value_name = "COMMAND", global = true)]
    pub stem_separator: Option<String>,
    /// Folders besides the libraries' that special features can be imported from, separated as in PATH.
    #[arg(long, env = "WITTY_IMPORT_FOLDERS", value_name = "LIST", global = true)]
    pub import_folders: Option<String>,
    /// Reverse proxies whose forwarded address is believed: addresses or networks, separated by commas.
    #[arg(long, env = "WITTY_TRUSTED_PROXIES", value_name = "LIST", global = true)]
    pub trusted_proxies: Option<String>,
    /// How much memory the server may use, such as 512M or 2G. Default: the server picks, from the computer.
    #[arg(long, env = "WITTY_MEMORY_LIMIT", value_name = "SIZE", global = true)]
    pub memory_limit: Option<String>,
    /// Let connections from outside the home network in, whatever Settings says.
    #[arg(long, env = "WITTY_REMOTE_ACCESS", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = BoolishValueParser::new(), global = true)]
    pub remote_access: Option<bool>,
    /// Let the first account be made from the home network without the setup code.
    #[arg(long, env = "WITTY_SETUP_FROM_HOME", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = BoolishValueParser::new(), global = true)]
    pub setup_from_home: Option<bool>,
    /// Let settings changed from another device name network shares and device paths.
    #[arg(long, env = "WITTY_ALLOW_NETWORK_PATHS", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = BoolishValueParser::new(), global = true)]
    pub allow_network_paths: Option<bool>,
    /// Let custom game cores be turned on in Settings.
    #[arg(long, env = "WITTY_GAMING_CUSTOM_CORES", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = BoolishValueParser::new(), global = true)]
    pub gaming_custom_cores: Option<bool>,
    /// Only this project's own modules may be added or run, whatever an administrator chooses. For whoever runs the
    /// computer when that is someone else.
    #[arg(long, env = "WITTY_ONLY_OFFICIAL_MODULES", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = BoolishValueParser::new(), global = true)]
    pub only_official_modules: Option<bool>,
    /// A folder with a signed module catalogue (catalog.json, catalog.json.sig) and its packages, offered beside the
    /// stores. Only the config file or this flag names one: it can't be set from another device.
    #[arg(long, value_name = "FOLDER", global = true)]
    pub local_module_store: Option<PathBuf>,
    /// The key that folder's catalogue has to be signed with, as ed25519:…. Without it: this project's own.
    #[arg(long, value_name = "KEY", global = true)]
    pub local_module_store_key: Option<String>,
    /// Serve the web app from web/dist-app on disk, instead of the copy inside the program.
    #[arg(long, env = "WITTY_DEV", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = BoolishValueParser::new(), global = true)]
    pub dev: Option<bool>,
    /// Shut down when standard input closes: how the tray app controls the server.
    #[arg(long, env = "WITTY_WATCH_STDIN", num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = BoolishValueParser::new(), global = true)]
    pub watch_stdin: Option<bool>,
    /// Run under Windows' service manager, which registered the server with this flag. Not for people.
    #[arg(long = "windows-service", hide = true, global = true)]
    pub windows_service: bool,
    /// Open the setup page in a browser on the first start (desktops only). On by default; WITTY_NO_BROWSER=1 and
    /// `--open-browser=false` turn it off.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = BoolishValueParser::new(), global = true)]
    pub open_browser: Option<bool>,
}

/// `config.toml`. A name it doesn't know stops the server, so that a typo is never quietly ignored.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct File {
    portable: Option<bool>,
    listen: Option<String>,
    data_dir: Option<PathBuf>,
    cache_dir: Option<PathBuf>,
    metadata_dir: Option<PathBuf>,
    transcode_dir: Option<PathBuf>,
    log_dir: Option<PathBuf>,
    log_level: Option<String>,
    ffmpeg: Option<PathBuf>,
    ffprobe: Option<PathBuf>,
    max_transcodes: Option<i64>,
    max_connections: Option<i64>,
    p2p_port: Option<i64>,
    public_url: Option<String>,
    remote_access: Option<bool>,
    setup_from_home: Option<bool>,
    allow_network_paths: Option<bool>,
    gaming_custom_cores: Option<bool>,
    only_official_modules: Option<bool>,
    local_module_store: Option<PathBuf>,
    local_module_store_key: Option<String>,
    stem_separator: Option<String>,
    trusted_proxies: Option<String>,
    import_folders: Option<String>,
    open_browser: Option<bool>,
    memory_limit: Option<Size>,
}

/// A size in the file: a number of bytes, or text such as "512M".
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Size {
    Bytes(u64),
    Text(String),
}

/// Everything decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The address to answer on.
    pub listen: SocketAddr,
    /// What set the address.
    pub set_by: SetBy,
    /// The server's own folder.
    pub data_dir: PathBuf,
    /// Where the data folder came from.
    pub data_from: DataFrom,
    /// Where cached things go.
    pub cache_dir: PathBuf,
    /// Where downloaded and made artwork goes.
    pub metadata_dir: PathBuf,
    /// Where transcoded video goes.
    pub transcode_dir: PathBuf,
    /// Where log files go.
    pub log_dir: PathBuf,
    /// What to log.
    pub log_level: String,
    /// The ffmpeg program, when one was named. A bare name is looked up on the path.
    pub ffmpeg: Option<PathBuf>,
    /// The ffprobe program, when one was named.
    pub ffprobe: Option<PathBuf>,
    /// How many transcodes run at once; 0 when nobody said, for the computer to decide.
    pub max_transcodes: u32,
    /// How many connections can be open at once.
    pub max_connections: u32,
    /// The peer-to-peer port: 0 lets the server choose one when it is first turned on.
    pub p2p_port: u16,
    /// The address links are made with, without a closing slash.
    pub public_url: Option<String>,
    /// Remote access is on whatever Settings says.
    pub remote_access: bool,
    /// The first account can be made from the home network without the setup code.
    pub setup_from_home: bool,
    /// Settings from another device may name network shares and device paths.
    pub allow_network_paths: bool,
    /// Custom game cores may be turned on in Settings.
    pub gaming_custom_cores: bool,
    /// Only this project's own modules may be added or run.
    pub only_official_modules: bool,
    /// A module store that is a folder on this computer, when one was named.
    pub local_module_store: Option<PathBuf>,
    /// The key its catalogue has to be signed with, when it isn't this project's own.
    pub local_module_store_key: Option<String>,
    /// The command line of the program that splits songs into stems, when there is one.
    pub stem_separator: Option<String>,
    /// Folders besides the libraries' that special features can be imported from.
    pub import_folders: Vec<PathBuf>,
    /// The reverse proxies whose forwarded address is believed.
    pub trusted_proxies: Vec<TrustedProxy>,
    /// The web app is served from disk.
    pub dev: bool,
    /// The server shuts down when standard input closes.
    pub watch_stdin: bool,
    /// The setup page opens in a browser on the first start, where there is a desktop.
    pub open_browser: bool,
    /// The most memory the server may use, in bytes, when one was named.
    pub memory_limit: Option<u64>,
    /// The class of computer this is, when `WITTY_MACHINE` says; otherwise it is measured.
    pub machine: Option<MachineClass>,
    /// How this run was started.
    pub started: Started,
    /// The folders whoever started the server named for WittyTuner to read (`WMS_TUNER_FILES`), as named.
    pub tuner_files: Vec<PathBuf>,
    /// Everything is beside the program: a config file there, or `portable = true`.
    pub portable: bool,
    /// The config file: the one that was asked for or found, else config.toml in the data folder, whether it's there
    /// or not. A new port is saved in it.
    pub file: PathBuf,
    /// Whether the config file is there.
    pub file_exists: bool,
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
    /// A file couldn't be read or written.
    #[error("The file {path} couldn't be read or written: {source}")]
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
    #[error("`{0}` isn't an address and port, such as 0.0.0.0:9797, [::]:9797 or :9797.")]
    Listen(String),
    /// The address is empty.
    #[error("--listen needs an address, such as :9797.")]
    ListenEmpty,
    /// A setting has a value it can't have.
    #[error("{name} {message}")]
    Invalid {
        /// The setting, as a key of the config file.
        name: &'static str,
        /// What's wrong, in words.
        message: String,
    },
    /// There's nowhere to keep data.
    #[error("There's no usual place for data on this system. Name a folder with --data.")]
    NoDataDir,
    /// The pointer names a folder that isn't there.
    #[error(
        "WittyMediaServer's data folder, {folder}, isn't there. If it's on a drive that isn't connected, connect it \
         and start again. To start again with no data instead, delete {pointer}."
    )]
    PointerFolder {
        /// The folder the pointer names.
        folder: PathBuf,
        /// The pointer file.
        pointer: PathBuf,
    },
    /// The data folder's own config file names the data folder.
    #[error(
        "{path} is in the data folder, so it can't say where the data folder is. Remove data-dir and portable from it."
    )]
    DataNamedInData {
        /// The file.
        path: PathBuf,
    },
    /// The current folder is gone.
    #[error("The folder {path} couldn't be worked out: {source}")]
    Folder {
        /// What was given.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
    /// A config file can't be started over.
    #[error("{0} is already there. Edit it instead.")]
    Exists(PathBuf),
}

impl Config {
    /// Puts together the options, the file and the defaults, as this computer is now.
    pub fn load(options: Options) -> Result<Config, Error> {
        Config::load_in(options, &Environment::current())
    }

    /// Puts together the options, the file and the defaults, on a computer that looks as `env` says.
    pub fn load_in(options: Options, env: &Environment) -> Result<Config, Error> {
        // The file asked for has to be there. Otherwise the first of the usual places that has one is used.
        let (found, beside_program) = match &options.config {
            Some(path) => (Some(absolute(path, env)?), false),
            None => match search_order(env).into_iter().find(|(p, _)| p.is_file()) {
                Some((path, beside)) => (Some(path), beside),
                None => (None, false),
            },
        };
        let mut file = match &found {
            Some(path) => read_file(path)?,
            None => File::default(),
        };
        let portable = beside_program || file.portable.unwrap_or(false);
        let mut base = found.as_deref().and_then(Path::parent).unwrap_or(&env.program_dir).to_path_buf();

        // The data folder: a flag or variable, the file, the folder beside the program, the usual place.
        let (data_dir, data_from) = if let Some(dir) = options.data_dir.filter(|d| !d.as_os_str().is_empty()) {
            let from_env = env.path("WITTY_DATA_DIR").is_some_and(|v| v == dir.as_os_str());
            let dir = absolute(&dir, env)?;
            // A service or a container set up for a server from before 0.10 names its folder in the old variable, and the
            // package or image names its own in the new one, where there's nothing yet.
            match before::old_variable(env) {
                Some(old) if from_env && !dir.join("server.db").is_file() && !before::is_old_data(&dir) => {
                    (old, DataFrom::Env)
                }
                _ => (dir, if from_env { DataFrom::Env } else { DataFrom::Flag }),
            }
        } else if let Some(dir) = file.data_dir.take().filter(|d| !d.as_os_str().is_empty()) {
            (from_folder(&base, dir), DataFrom::Config)
        } else if portable {
            (base.join("data"), DataFrom::Portable)
        } else {
            default_data_dir(env)?
        };

        // With no file anywhere, the data folder may have one: where Settings saves the port.
        let (path, file_exists) = match found {
            Some(path) => (path, true),
            None => {
                let path = data_dir.join(FILE_NAME);
                if path.is_file() {
                    file = read_file(&path)?;
                    if file.data_dir.is_some() || file.portable.is_some() {
                        return Err(Error::DataNamedInData { path });
                    }
                    base = data_dir.clone();
                    (path, true)
                } else {
                    (path, false)
                }
            }
        };

        // The address.
        let given = match options.listen {
            // An empty variable is no variable. An empty flag is a mistake.
            Some(l) if l.is_empty() && env.vars.contains_key("WITTY_LISTEN") => None,
            Some(l) if l.is_empty() => return Err(Error::ListenEmpty),
            other => other,
        };
        let in_file = file.listen.take().filter(|l| !l.is_empty());
        // The port of a server from before 0.10 stays. An image's own port, the usual one, isn't a person's choice.
        let images = env.is_on("WITTY_DOCKER") && env.vars.contains_key("WMS_LISTEN");
        let usual = |l: &str| parse_listen(l).ok() == parse_listen(DEFAULT_LISTEN).ok();
        let given = given.filter(|l| !(images && usual(l)) || before::listen(env, &data_dir).is_none());
        let in_file = in_file.or_else(|| before::listen(env, &data_dir));
        let set_by = match (&given, &in_file) {
            (Some(_), _) => SetBy::Command,
            (None, Some(_)) => SetBy::File,
            (None, None) => SetBy::Default,
        };
        let listen = parse_listen(&given.or(in_file).unwrap_or_else(|| DEFAULT_LISTEN.into()))?;

        // Folders: the flag or variable (from where the server started), the file's (from the file), the default.
        let folder = |command: Option<PathBuf>, in_file: Option<PathBuf>, default: PathBuf| -> Result<PathBuf, Error> {
            match (command.filter(|p| !p.as_os_str().is_empty()), in_file.filter(|p| !p.as_os_str().is_empty())) {
                (Some(dir), _) => absolute(&dir, env),
                (None, Some(dir)) => Ok(from_folder(&base, dir)),
                (None, None) => Ok(default),
            }
        };
        let cache_dir = folder(options.cache_dir, file.cache_dir.take(), data_dir.join("cache"))?;
        let metadata_dir = folder(options.metadata_dir, file.metadata_dir.take(), cache_dir.join("images"))?;
        let transcode_dir = folder(options.transcode_dir, file.transcode_dir.take(), data_dir.join("transcode"))?;
        let log_dir = folder(options.log_dir, file.log_dir.take(), data_dir.join("logs"))?;

        let local_module_store = folder(options.local_module_store, file.local_module_store.take(), PathBuf::new())?;

        // Programs. A name with no folder in it is looked up on the path, so it stays as it is.
        let program = |command: Option<PathBuf>, in_file: Option<PathBuf>| {
            command.filter(|p| !p.as_os_str().is_empty()).or_else(|| {
                let p = in_file.filter(|p| !p.as_os_str().is_empty())?;
                Some(if p.components().count() > 1 { from_folder(&base, p) } else { p })
            })
        };
        let ffmpeg = program(options.ffmpeg, file.ffmpeg.take());
        let ffprobe = program(options.ffprobe, file.ffprobe.take());

        // Numbers.
        let number = |name, command: Option<i64>, in_file: Option<i64>, default: u32, least: u32, message: String| {
            let n = command.or(in_file).unwrap_or(default.into());
            u32::try_from(n).ok().filter(|n| *n >= least).ok_or(Error::Invalid { name, message })
        };
        // 0 when nothing is said: the server then goes by the computer.
        let max_transcodes = match options.max_transcodes.or(file.max_transcodes) {
            None => 0,
            said => number("max-transcodes", said, None, 1, 1, "must be at least 1.".into())?,
        };
        let max_connections = number(
            "max-connections",
            options.max_connections,
            file.max_connections,
            DEFAULT_MAX_CONNECTIONS,
            MIN_CONNECTIONS,
            format!("must be at least {MIN_CONNECTIONS}: a single browser can use that many."),
        )?;
        let p2p_port = options.p2p_port.or(file.p2p_port).unwrap_or(0);
        let p2p_port = u16::try_from(p2p_port)
            .ok()
            .filter(|p| *p == 0 || *p >= 1024)
            .ok_or(Error::Invalid { name: "p2p-port", message: "must be 0, or between 1024 and 65535.".into() })?;

        // Text.
        let text = |command: Option<String>, in_file: Option<String>| {
            command.filter(|t| !t.is_empty()).or(in_file.filter(|t| !t.is_empty()))
        };
        let public_url = match text(options.public_url, file.public_url.take()) {
            Some(url) if !url.contains("://") => {
                return Err(Error::Invalid {
                    name: "public-url",
                    message: format!("`{url}` isn't an address with http:// or https:// in front."),
                });
            }
            other => other.map(|u| u.trim_end_matches('/').to_owned()),
        };
        let trusted_proxies =
            TrustedProxy::parse_list(&text(options.trusted_proxies, file.trusted_proxies.take()).unwrap_or_default())?;
        let memory_limit = match (options.memory_limit.filter(|m| !m.is_empty()), file.memory_limit.take()) {
            (Some(text), _) => parse_size(&text)?,
            (None, Some(Size::Text(text))) if !text.is_empty() => parse_size(&text)?,
            (None, Some(Size::Bytes(n))) => Some(n).filter(|n| *n > 0),
            (None, _) => None,
        };

        // Switches. A flag or variable beats the file.
        let on = |command: Option<bool>, in_file: Option<bool>| command.or(in_file).unwrap_or(false);
        let open_browser = options
            .open_browser
            .or_else(|| env.is_on("WITTY_NO_BROWSER").then_some(false))
            .or(file.open_browser)
            .unwrap_or(true);

        Ok(Config {
            listen,
            set_by,
            data_dir,
            data_from,
            cache_dir,
            metadata_dir,
            transcode_dir,
            log_dir,
            log_level: text(options.log_level, file.log_level.take()).unwrap_or_else(|| "info".into()),
            ffmpeg,
            ffprobe,
            max_transcodes,
            max_connections,
            p2p_port,
            public_url,
            remote_access: on(options.remote_access, file.remote_access),
            setup_from_home: on(options.setup_from_home, file.setup_from_home),
            allow_network_paths: on(options.allow_network_paths, file.allow_network_paths),
            gaming_custom_cores: on(options.gaming_custom_cores, file.gaming_custom_cores),
            only_official_modules: on(options.only_official_modules, file.only_official_modules),
            local_module_store: Some(local_module_store).filter(|p| !p.as_os_str().is_empty()),
            local_module_store_key: text(options.local_module_store_key, file.local_module_store_key.take()),
            stem_separator: text(options.stem_separator, file.stem_separator.take()),
            trusted_proxies,
            import_folders: std::env::split_paths(
                &text(options.import_folders, file.import_folders.take()).unwrap_or_default(),
            )
            .filter(|p| p.is_absolute())
            .collect(),
            dev: on(options.dev, None),
            watch_stdin: on(options.watch_stdin, None),
            open_browser,
            memory_limit,
            machine: env.var("WITTY_MACHINE").and_then(|m| MachineClass::parse(&m)),
            started: Started::read(env).service(options.windows_service),
            tuner_files: started::tuner_files(env),
            portable,
            file: path,
            file_exists,
        })
    }

    /// Uses another data folder, after a move: every folder that was inside the old one moves with it, and folders set
    /// to somewhere else stay where they are.
    pub fn move_data_dir(&mut self, to: &Path) {
        let from = std::mem::replace(&mut self.data_dir, to.to_path_buf());
        for dir in [&mut self.cache_dir, &mut self.metadata_dir, &mut self.transcode_dir, &mut self.log_dir] {
            if let Ok(inside) = dir.strip_prefix(&from) {
                *dir = to.join(inside);
            }
        }
    }

    /// Makes the folders the server keeps things in that are missing, each closed to other accounts. The data folder is
    /// the database's to make.
    pub fn make_folders(&self) -> std::io::Result<()> {
        for dir in [&self.transcode_dir, &self.cache_dir, &self.metadata_dir, &self.log_dir] {
            let new = !dir.exists();
            std::fs::create_dir_all(dir)?;
            #[cfg(unix)]
            if new {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o750))?;
            }
            #[cfg(not(unix))]
            let _ = new;
        }
        Ok(())
    }

    /// Whether the setup page should open in a browser now: it's wanted, there's a screen, and nothing runs the server
    /// without a person (a service, the tray app, a container, a second quiet copy).
    pub fn should_open_browser(&self) -> bool {
        let s = &self.started;
        self.open_browser && s.desktop && !s.no_dialog && !s.supervised && !s.docker && !self.watch_stdin
    }
}

/// `path` as a full path: one that isn't is taken from `base`.
fn from_folder(base: &Path, path: PathBuf) -> PathBuf {
    if path.is_absolute() { path } else { base.join(path) }
}

fn read_file(path: &Path) -> Result<File, Error> {
    let text = std::fs::read_to_string(path).map_err(|source| Error::Read { path: path.into(), source })?;
    toml::from_str::<File>(&text).map_err(|e| Error::Parse { path: path.into(), message: e.to_string() })
}

/// The `listen` a config file's text says, when it says one.
fn listen_in(path: &Path, text: &str) -> Result<Option<String>, Error> {
    let file = toml::from_str::<File>(text).map_err(|e| Error::Parse { path: path.into(), message: e.to_string() })?;
    Ok(file.listen.filter(|l| !l.is_empty()))
}

/// An address and port. `:9797` means every network card.
fn parse_listen(text: &str) -> Result<SocketAddr, Error> {
    let full = if text.starts_with(':') { format!("[::]{text}") } else { text.to_owned() };
    full.parse().map_err(|_| Error::Listen(text.to_owned()))
}

/// A size such as `512M`, `2G`, `1.5G` or a plain number of bytes. `0` is no limit.
fn parse_size(text: &str) -> Result<Option<u64>, Error> {
    let bad =
        || Error::Invalid { name: "memory-limit", message: format!("`{text}` isn't a size, such as 512M or 2G.") };
    let lower = text.trim().to_ascii_lowercase();
    let lower = lower.trim_end_matches('b').trim_end_matches('i');
    let (digits, unit) = match lower.chars().last() {
        Some('k') => (&lower[..lower.len() - 1], 1u64 << 10),
        Some('m') => (&lower[..lower.len() - 1], 1 << 20),
        Some('g') => (&lower[..lower.len() - 1], 1 << 30),
        Some('t') => (&lower[..lower.len() - 1], 1 << 40),
        _ => (lower, 1),
    };
    let number: f64 = digits.trim().parse().map_err(|_| bad())?;
    if !number.is_finite() || !(0.0..1e18).contains(&number) {
        return Err(bad());
    }
    // A whole number of bytes, on purpose.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    let bytes = (number * unit as f64).round() as u64;
    Ok(Some(bytes).filter(|b| *b > 0))
}

fn absolute(path: &Path, env: &Environment) -> Result<PathBuf, Error> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    let base = if env.cwd.as_os_str().is_empty() {
        std::env::current_dir().map_err(|source| Error::Folder { path: path.into(), source })?
    } else {
        env.cwd.clone()
    };
    Ok(base.join(path))
}

#[cfg(test)]
mod tests;
