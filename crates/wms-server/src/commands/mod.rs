// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The program's commands. `wittymediaserver help` lists them from the `Command` enum, so a command another area adds
//! goes in three places: a file here (or a new function in one), a variant in `Command` with a doc comment (its line in
//! the list), and an arm in `run` below. `main.rs` only parses and calls `run`.

mod account;
pub mod areas;
mod config;
pub mod daily_mixes;
pub mod diag;
pub mod drives;
pub mod features;
mod metadata;
pub mod morning;
mod update;
pub mod watch;
pub mod weekly;

use wms_config::{Config, Options};
use wms_core::Db;

pub use account::{forget_setup_code, keep_setup_code};
pub use config::ConfigCommand;
pub use update::Updating;

/// Every command.
#[derive(Debug, clap::Subcommand)]
pub enum Command {
    /// Start the server. This is what happens with no command; the flags work with it too.
    Serve,
    /// Print the version.
    Version,
    /// Backups of the server's data: make one, list them, look inside one, restore one, or undo a restore.
    #[command(subcommand)]
    Backup(wms_backup::commands::Backup),
    /// Start the server's data over, as a new install. A copy is kept unless you ask for it to be deleted.
    Reset(wms_backup::commands::Reset),
    /// Exit 0 when the server on this computer answers, 1 when it doesn't: for a container's health check.
    Health,
    /// What the server starts with: its config file, its folders and its port.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Find and fix problems with this server's data and install, with the server stopped.
    Doctor(Box<wms_diag::doctor::DoctorArgs>),
    /// Put titles right by hand: a text file for each, written, checked and applied from a terminal.
    #[command(subcommand)]
    Metadata(metadata::MetadataCommand),
    /// Which hardware video encoders this computer has, and whether they work.
    Hardware(wms_diag::hardware::HardwareArgs),
    /// Log files: make a ZIP of recent logs to send when asking for help, or a copy of one log with names removed.
    #[command(subcommand)]
    Logs(Box<wms_diag::logs_cmd::LogsCommand>),
    /// Turns off an account's two-factor sign-in and signs it out everywhere, for a lost phone and lost recovery codes.
    /// It works on the server's own computer only, where its data is.
    #[command(name = "reset-2fa")]
    ResetTwoFactor {
        /// The name the account signs in with.
        name: String,
    },
    /// Stops asking anyone for two-factor sign-in, for an administrator the server's own rule keeps out. Accounts that
    /// have it on keep it. It works on the server's own computer only, where its data is.
    #[command(name = "reset-2fa-rule")]
    ResetTwoFactorRule,
    /// A new password for an account that can't sign in, or the list of accounts' names. It works on the server's own
    /// computer only, where its data is, and signs the account out everywhere. The password is asked for twice, or
    /// made up (`--generate`) or read from input (`--password-stdin`), never taken from the command line.
    #[command(name = "reset-password")]
    ResetPassword(account::ResetPassword),
    /// After an update to a new minor version: finish the setup the web page would ask for, in a terminal, with the
    /// server stopped. Try `setup --post-update --help`.
    Setup {
        /// What `setup` is asked, in the order given (`--post-update`, `--update <module>`, `--remove <module>`,
        /// `--remove-all`, `--finish`, `--help`).
        #[arg(allow_hyphen_values = true, trailing_var_arg = true, num_args = 0.., value_name = "OPTIONS")]
        args: Vec<String>,
    },
}

/// Why a command failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The settings are wrong.
    #[error(transparent)]
    Config(#[from] wms_config::Error),
    /// The log couldn't start.
    #[error(transparent)]
    Log(#[from] wms_log::Error),
    /// The database couldn't be opened.
    #[error(transparent)]
    Database(#[from] wms_db::Error),
    /// The rules refused.
    #[error(transparent)]
    Core(#[from] wms_core::Error),
    /// No such account.
    #[error("No account is called {0}.")]
    NoAccount(String),
    /// The port can't be used.
    #[error(transparent)]
    Port(#[from] wms_config::PortProblem),
    /// The port couldn't be saved in the data folder.
    #[error(transparent)]
    InData(#[from] wms_config::InDataError),
    /// `--in-data` with no folder named.
    #[error("--in-data needs --data, the folder the server keeps its data in.")]
    InDataNeedsData,
    /// A flag or variable sets the port, so the file can't.
    #[error("--listen or WITTY_LISTEN sets the port, and they outrank the config file. Change it there.")]
    PortSetElsewhere,
    /// The server can't start: what was wrong has been said, and the program ends with this code.
    #[error("")]
    Exit(i32),
    /// Something refused, in words to show.
    #[error("{0}")]
    Refused(String),
    /// The system refused something.
    #[error("The system refused something the server needs: {0}")]
    System(#[from] std::io::Error),
}

impl Error {
    /// The exit code: what the program ends with.
    pub fn code(&self) -> u8 {
        match self {
            Error::Exit(code) => u8::try_from(*code).unwrap_or(1),
            _ => 1,
        }
    }
}

/// What lives as long as the server and is dropped last: the log, the mark of a run that hasn't ended, and the pace
/// of background work on this computer.
pub struct Kept {
    /// Keeps the log going until the server ends.
    pub _log: wms_log::Log,
    /// Says this run hasn't ended; removed when the server stops cleanly, so the next start can tell.
    pub _marker: Option<wms_log::crash::RunMarker>,
    /// How much this computer can take: holds back background work on a small one.
    pub pace: wms_diag::pace::Pace,
}

impl Kept {
    /// The running log.
    pub fn logger(&self) -> wms_log::Logger {
        self._log.logger()
    }
}

/// What a server needs to run: everything is decided and open.
pub struct Prepared {
    /// The data folder, claimed: no other server can use it while this is kept.
    pub started: Box<wms_instance::start::Started>,
    /// This run's record: how the last one ended, and why this one stops.
    pub recorder: wms_instance::RunRecorder,
    /// Looks for updates and installs them; `None` when the program can't tell where its files are.
    pub updating: Option<Updating>,
    /// What was decided.
    pub config: Config,
    /// The database.
    pub db: Db,
    /// What is kept until the server ends.
    pub _log: Kept,
}

/// What a command leaves to do.
pub enum Outcome {
    /// It's finished.
    Done,
    /// Start the server.
    Serve(Box<Prepared>),
}

/// Runs a command, or prepares the server when there is none (or `serve`).
pub fn run(command: Option<Command>, options: Options) -> Result<Outcome, Error> {
    match &command {
        Some(Command::Version) => {
            println!("wittymediaserver {}", env!("CARGO_PKG_VERSION"));
            return Ok(Outcome::Done);
        }
        // Writes the starter file where the config would be found, so it needs no config.
        Some(Command::Config(ConfigCommand::Init { portable })) => {
            config::init(*portable)?;
            return Ok(Outcome::Done);
        }
        Some(Command::Config(ConfigCommand::Port { port: Some(port), in_data: true })) => {
            config::port_in_data(options.data_dir.as_deref(), *port)?;
            return Ok(Outcome::Done);
        }
        // They look at the data folder with the server stopped, so they take no claim on it.
        Some(Command::Doctor(_)) | Some(Command::Logs(_)) => {
            return match command {
                Some(Command::Doctor(args)) => finish(doctor_code(*args)),
                Some(Command::Logs(args)) => finish(wms_diag::logs_cmd::run_code(*args)),
                _ => Ok(Outcome::Done),
            };
        }
        _ => {}
    }
    let mut config = Config::load(options)?;
    // These only read or write the config file, so they work while the server runs.
    if let Some(Command::Config(command)) = command {
        command.run(&config)?;
        return Ok(Outcome::Done);
    }
    if let Some(Command::Hardware(args)) = command {
        return finish(wms_diag::hardware::run_code(args, config.ffmpeg.clone()));
    }
    if let Some(Command::Health) = command {
        return match wms_instance::commands::run_health(config.listen) {
            0 => Ok(Outcome::Done),
            code => Err(Error::Exit(code)),
        };
    }
    if let Some(Command::Metadata(command)) = &command {
        return exit(metadata::run(command, &config));
    }
    // These read the database without opening it for writing, so they work beside a running server; what they change
    // waits for its next start.
    if let Some(Command::Backup(backup)) = command {
        let folders = backup_folders(&config);
        return exit(backup.run(&folders, env!("CARGO_PKG_VERSION"), &areas()));
    }
    if let Some(Command::Reset(reset)) = &command {
        let libraries = wms_backup::commands::library_folders(&config.data_dir);
        return exit(reset.run(&reset_folders(&config), &libraries));
    }
    // Works on the data folder with the server stopped, so it opens the database itself, and only when it must.
    if let Some(Command::Setup { args }) = &command {
        return match update::setup(&config, args) {
            0 => Ok(Outcome::Done),
            code => Err(Error::Exit(code)),
        };
    }
    // Not the usual open: that makes a new, empty database in a folder that was mistyped.
    let recovers = matches!(
        command,
        Some(Command::ResetPassword(_) | Command::ResetTwoFactor { .. } | Command::ResetTwoFactorRule)
    );
    if recovers && !config.data_dir.join(wms_db::FILE).exists() {
        let folder = config.data_dir.display();
        return Err(Error::Refused(format!(
            "There's no server database in {folder}. `wittymediaserver config path` shows the folder in use, and --data <folder> chooses another."
        )));
    }
    if recovers {
        account::data_owner_ok(&config.data_dir)?;
    }
    // The server claims its data folder before anything else touches it, and applies a move waiting from last time.
    let started = match &command {
        None | Some(Command::Serve) => Some(claim(&mut config)?),
        _ => None,
    };
    // First: the log goes in this folder, so it has to be ours, and closed to other accounts.
    wms_db::prepare_folder(&config.data_dir)?;
    config.make_folders()?;
    let log = wms_log::start(&config.log_dir, &config.log_level)?;
    // A reset, a restore or a repair asked for last time is carried out before the database opens.
    if started.is_some() {
        let report = wms_backup::start(&backup_folders(&config), &reset_folders(&config));
        if let Some(reset) = &report.reset {
            tracing::info!(?reset, "the data was started over");
        }
        if let Some(restore) = &report.restore {
            tracing::info!(?restore, "a backup was restored");
        }
        if let Some(repair) = &report.repair {
            tracing::info!(?repair, "the database was repaired");
        }
    }
    // Only a server that runs marks itself and leaves crash reports.
    let serving = started.is_some();
    let db = Db::open(&config.data_dir)?;
    match command {
        Some(Command::ResetTwoFactor { name }) => {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(account::reset_two_factor(db, name))?;
            Ok(Outcome::Done)
        }
        Some(Command::ResetTwoFactorRule) => {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(account::reset_two_factor_rule(db))?;
            Ok(Outcome::Done)
        }
        Some(Command::ResetPassword(args)) => {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(account::reset_password_here(db, args))?;
            Ok(Outcome::Done)
        }
        _ => {
            let Some(started) = started else { return Ok(Outcome::Done) };
            if let Some(warning) = started.lock_warning() {
                tracing::warn!("{warning}");
            }
            let env = |name: &str| std::env::var(name).ok();
            let by = wms_instance::StartedBy::detect(&wms_instance::runlog::Env {
                var: &env,
                watch_stdin: config.watch_stdin,
                as_service: false,
                in_container: config.started.docker,
                terminal: std::io::IsTerminal::is_terminal(&std::io::stdin()),
                desktop: config.should_open_browser(),
            });
            if let Err(error) = wms_instance::datahome::write_readme(&config.data_dir) {
                tracing::debug!(%error, "the data folder's README couldn't be written");
            }
            let kept = keep(&config, log, serving);
            let recorder = started.record(env!("CARGO_PKG_VERSION"), by)?;
            recorder.set_log_dir(&config.log_dir);
            recorder.log_start(env!("CARGO_PKG_VERSION"));
            let updating = Updating::prepare(&config, &recorder);
            Ok(Outcome::Serve(Box::new(Prepared { started, recorder, updating, config, db, _log: kept })))
        }
    }
}

/// Ends a command that reports with a number: 0 is done.
fn finish(code: u8) -> Result<Outcome, Error> {
    match code {
        0 => Ok(Outcome::Done),
        code => Err(Error::Exit(i32::from(code))),
    }
}

/// Runs `doctor` on the terminal. No part of the server runs, so there is nothing for it
/// to ask but the files.
fn doctor_code(args: wms_diag::doctor::DoctorArgs) -> u8 {
    let stdin = std::io::stdin();
    wms_diag::doctor::run_with(
        args,
        wms_diag::doctor::Hooks {
            module_host: Some(std::sync::Arc::new(update::Reinstall)),
            areas: areas(),
            metadata: Some(std::sync::Arc::new(wms_library::Repair)),
            ..wms_diag::doctor::Hooks::default()
        },
        &mut stdin.lock(),
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    )
}

/// Sets up what a running server needs next to its log: a crash report when a part panics, a mark that finds the
/// last run's unclean stop, the log settings, and the pace of this computer.
fn keep(config: &Config, log: wms_log::Log, serving: bool) -> Kept {
    let logger = log.logger();
    let machine = config.machine.and_then(|m| wms_diag::pace::MachineClass::parse(&format!("{m:?}")));
    let pace = wms_diag::pace::Pace::new(machine);
    let crash_dir = config.data_dir.join("crash");
    let mut marker = None;
    if serving {
        wms_log::crash::install_panic_hook(crash_dir.clone(), Some(logger.clone()));
        match wms_log::crash::RunMarker::start(&config.data_dir, &crash_dir, &config.log_dir) {
            Ok((mark, report)) => {
                if let Some(report) = report {
                    tracing::warn!(target: "server", report = %report.display(), "the last run did not stop cleanly");
                }
                // Its last words are for a crash: the log has files of its own.
                if mark.keeps_errors() {
                    logger.set_console(false);
                }
                marker = Some(mark);
            }
            Err(error) => {
                tracing::warn!(target: "server", "can't mark this run, so an unclean stop won't be noticed: {error}")
            }
        }
    }
    // The saved log settings are applied once the database's tables are ready (`diag::start`); until then the
    // recorders start with their defaults.
    logger.set_flight(true);
    logger.watch_room(wms_diag::machine::free_bytes);
    logger.trace().set_on(wms_log::settings::trace_default(pace.class() == wms_diag::pace::MachineClass::Roomy));
    Kept { _log: log, _marker: marker, pace }
}

/// Claims the data folder for this server, and applies a move of it that was asked for last time. A move changes the
/// folder this run uses, and with it every folder that was inside it.
fn claim(config: &mut Config) -> Result<Box<wms_instance::start::Started>, Error> {
    let environment = wms_config::Environment::current();
    if let Some(words) = environment.unwritable_data(&config.data_dir, wms_config::ids()) {
        return Err(Error::Refused(words));
    }
    let point_at = |dir: &std::path::Path| {
        let pointer = wms_config::Pointer { data_dir: dir.to_path_buf(), choice: None, at: 0 };
        wms_config::write_pointer(&environment, pointer).map_err(std::io::Error::other)
    };
    let options = wms_instance::start::Options {
        data_dir: config.data_dir.clone(),
        listen: config.listen,
        open_port: &wms_http::open_port,
        restarted: config.started.restarted,
        watch_stdin: config.watch_stdin,
        point_at: &point_at,
        free_bytes: &wms_diag::machine::free_bytes,
        same_folder: &wms_instance::datahome::same,
    };
    let started = match wms_instance::start::begin(&options) {
        wms_instance::start::Begin::Go(started) => started,
        wms_instance::start::Begin::Exit(code) => return Err(Error::Exit(code)),
    };
    if started.data_dir != config.data_dir {
        config.move_data_dir(&started.data_dir);
    }
    Ok(started)
}

/// Every area of the database this server keeps, the core's first. A backup is restored into a database built from
/// these, so a crate that keeps tables is listed here and nowhere else needs to know.
pub fn areas() -> Vec<wms_db::Area> {
    vec![
        wms_db::core_area(),
        wms_core::activity_area(),
        wms_library::area(),
        wms_lyrics::area(),
        wms_modules::area(),
        wms_notify::area(),
        wms_diag::service::area(),
        wms_remote::area(),
        wms_p2p::area(),
        wms_share::area(),
    ]
}

/// The folders a backup reads and writes.
pub fn backup_folders(config: &Config) -> wms_backup::Folders {
    let mut folders = wms_backup::Folders::new(config.data_dir.clone());
    folders.images = config.metadata_dir.clone();
    folders
}

/// The folders a backup folder can't be chosen inside.
pub fn backup_protected(config: &Config) -> Vec<std::path::PathBuf> {
    let mut folders = vec![
        config.cache_dir.clone(),
        config.transcode_dir.clone(),
        config.metadata_dir.clone(),
        config.log_dir.clone(),
    ];
    folders.extend(std::env::current_exe().ok().and_then(|p| p.parent().map(std::path::Path::to_path_buf)));
    folders
}

/// Where the running server keeps things, for the repair page.
pub fn doctor_settings(config: &Config, address: std::net::SocketAddr) -> wms_diag::doctor::Settings {
    let mut s = wms_diag::doctor::Settings::new(config.data_dir.clone(), env!("CARGO_PKG_VERSION"));
    s.cache.clone_from(&config.cache_dir);
    s.images.clone_from(&config.metadata_dir);
    s.transcode.clone_from(&config.transcode_dir);
    s.log_dir.clone_from(&config.log_dir);
    s.config_file = Some(config.file.clone());
    s.program = std::env::current_exe().ok().and_then(|p| p.parent().map(std::path::Path::to_path_buf));
    s.listen = Some(address.to_string());
    s.ffmpeg.clone_from(&config.ffmpeg);
    s.ffprobe.clone_from(&config.ffprobe);
    s.areas = areas();
    s.metadata = std::sync::Arc::new(wms_library::Repair);
    s
}

/// What a reset starts over, and what it leaves alone.
pub fn reset_folders(config: &Config) -> wms_backup::reset::Folders {
    wms_backup::reset::Folders {
        data: config.data_dir.clone(),
        others: vec![config.cache_dir.clone(), config.transcode_dir.clone(), config.metadata_dir.clone()],
        program: std::env::current_exe().ok(),
        config: config.file_exists.then(|| config.file.clone()),
    }
}

/// Ends a command with its exit code: 0 is done, anything else has been explained already.
fn exit(code: i32) -> Result<Outcome, Error> {
    if code == 0 { Ok(Outcome::Done) } else { Err(Error::Exit(code)) }
}

/// Asks for a folder with this desktop's own window, and waits until it's closed.
pub fn pick_folder() -> wms_http::Picked {
    use wittymediaserver_tray::desktop::{self, Error};
    match desktop::pick_folder("Choose a folder with your media") {
        Ok(folder) => wms_http::Picked::Folder(folder),
        Err(Error::Cancelled) => wms_http::Picked::Nothing,
        Err(Error::Unavailable) => wms_http::Picked::NoDesktop,
    }
}

/// Whether this desktop's system can be asked for an administrator's rights: not without a desktop, and elsewhere than on
/// a Mac or Windows not without polkit.
pub fn can_raise() -> bool {
    let there = |dir: std::path::PathBuf| dir.join("pkexec").is_file();
    let asks = cfg!(any(windows, target_os = "macos"))
        || std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(there));
    asks && !wittymediaserver_tray::desktop::headless()
}

/// Asks this desktop's system for an administrator's rights, for the helper that lists folders: this program again.
pub fn raise_for_folders(meeting: &std::path::Path) -> wms_http::Raising {
    use wms_http::Raising::{Asked, Unavailable};
    if !can_raise() {
        return Unavailable;
    }
    let Ok(me) = std::env::current_exe() else { return Unavailable };
    let mut command = raised(&me, &[wms_http::FOLDERS_AS_ADMIN, &meeting.to_string_lossy()]);
    let none = std::process::Stdio::null;
    match command.stdin(none()).stdout(none()).stderr(none()).spawn() {
        Ok(prompt) => Asked(prompt),
        Err(error) => {
            tracing::warn!(%error, "the system has no way to ask for an administrator");
            Unavailable
        }
    }
}

/// Text in single quotes, as a shell reads it.
#[cfg(any(target_os = "macos", test))]
fn shell_word(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// What AppleScript is given to run a program as an administrator.
#[cfg(any(target_os = "macos", test))]
fn apple_script(me: &str, args: &[&str]) -> String {
    let line = std::iter::once(&me).chain(args).map(|w| shell_word(w)).collect::<Vec<_>>().join(" ");
    let script = line.replace('\\', r"\\").replace('"', "\\\"");
    format!(
        "do shell script \"{script}\" with prompt \"WittyMediaServer wants to look into folders it can't open. It only \
         looks: nothing is changed.\" with administrator privileges"
    )
}

/// What PowerShell is given to run a program as an administrator, without a window. A path can't have a `"` on Windows.
#[cfg(any(windows, test))]
fn powershell(me: &str, args: &[&str]) -> String {
    let quoted = |text: &str| format!("'{}'", text.replace('\'', "''"));
    let list = args.iter().map(|a| quoted(&format!("\"{a}\""))).collect::<Vec<_>>().join(",");
    format!("Start-Process -Verb RunAs -WindowStyle Hidden -FilePath {} -ArgumentList {list}", quoted(me))
}

/// A program with an administrator's rights, which the system asks for: the password dialog on a Mac, User Account
/// Control on Windows, polkit elsewhere. It ends with a failure when the answer is no.
fn raised(me: &std::path::Path, args: &[&str]) -> std::process::Command {
    #[cfg(target_os = "macos")]
    {
        let mut command = std::process::Command::new("/usr/bin/osascript");
        command.args(["-e", &apple_script(&me.to_string_lossy(), args)]);
        command
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = std::process::Command::new("powershell");
        command.args(["-NoProfile", "-NonInteractive", "-Command", &powershell(&me.to_string_lossy(), args)]);
        command.creation_flags(0x0800_0000);
        command
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let mut command = std::process::Command::new("pkexec");
        command.arg(me).args(args);
        command
    }
}

#[cfg(test)]
mod tests {
    use super::{apple_script, areas, powershell};

    #[test]
    fn a_path_can_say_nothing_to_what_raises_the_helper() {
        let script = apple_script("/Apps/it's \"here\"", &["x", "/tmp/a b"]);
        assert!(
            script.starts_with(r#"do shell script "'/Apps/it'\\''s \"here\"' 'x' '/tmp/a b'" with prompt "#),
            "{script}"
        );
        assert_eq!(
            powershell(r"C:\it's here\w.exe", &["x", r"C:\a b\s.json"]),
            r#"Start-Process -Verb RunAs -WindowStyle Hidden -FilePath 'C:\it''s here\w.exe' -ArgumentList '"x"','"C:\a b\s.json"'"#
        );
    }

    /// Every table any area of this server keeps is in a part of a backup, or is never in one, so that a backup
    /// doesn't silently leave a table out. Every area is built here, so a new one is held to this too.
    #[test]
    fn every_table_of_every_area_is_in_a_part_of_a_backup_or_never() {
        let dir = tempfile::tempdir().expect("folder");
        wms_db::build(dir.path(), &areas()).expect("every area");
        let c = wms_db::rusqlite::Connection::open(dir.path().join(wms_db::FILE)).expect("open");
        let mut q = c.prepare("SELECT name, sql FROM sqlite_master WHERE type = 'table'").expect("prepare");
        let tables: Vec<(String, String)> =
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).expect("query").map(|r| r.expect("row")).collect();
        let derived: Vec<&str> =
            tables.iter().filter(|(_, sql)| sql.starts_with("CREATE VIRTUAL")).map(|(n, _)| n.as_str()).collect();
        assert!(!derived.is_empty(), "the library has a search index, so this checks the derived tables too");
        for (table, _) in &tables {
            if derived.iter().any(|d| table == d || table.starts_with(&format!("{d}_"))) || table.starts_with("sqlite_")
            {
                continue;
            }
            assert!(
                wms_backup::TABLE_PARTS.iter().any(|(t, _)| t == table)
                    || wms_backup::NEVER_TABLES.contains(&table.as_str()),
                "{table} isn't in any part of a backup and isn't marked as never: choose one in wms-backup's parts.rs"
            );
        }
    }

    #[test]
    fn the_areas_are_listed_once_each_with_the_core_first() {
        let list = areas();
        assert_eq!(list[0].name, wms_db::CORE);
        let mut names: Vec<&str> = list.iter().map(|a| a.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), list.len());
    }
}
