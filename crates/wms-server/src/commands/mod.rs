// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The program's commands. `wittymediaserver help` lists them from the `Command` enum, so a command another area adds
//! goes in three places: a file here (or a new function in one), a variant in `Command` with a doc comment (its line in
//! the list), and an arm in `run` below. `main.rs` only parses and calls `run`.

mod account;
mod config;
mod gone;
mod update;

use wms_config::{Config, Options};
use wms_core::Db;

pub use config::ConfigCommand;
pub use gone::Gone;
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
    /// Turns off an account's two-factor sign-in and signs it out everywhere, for a lost phone and lost recovery codes.
    /// It works on the server's own computer only, where its data is.
    #[command(name = "reset-2fa")]
    ResetTwoFactor {
        /// The name the account signs in with.
        name: String,
    },
    /// After an update to a new minor version: finish the setup the web page would ask for, in a terminal, with the
    /// server stopped. Try `setup --post-update --help`.
    Setup {
        /// What `setup` is asked, in the order given (`--post-update`, `--update <module>`, `--remove <module>`,
        /// `--remove-all`, `--finish`, `--help`).
        #[arg(allow_hyphen_values = true, trailing_var_arg = true, num_args = 0.., value_name = "OPTIONS")]
        args: Vec<String>,
    },
    /// Gone: the disc tools are in the disc modules' own projects.
    #[command(hide = true)]
    Disc(Gone),
    /// Gone: the disc tools are in the disc modules' own projects.
    #[command(hide = true)]
    Dvd(Gone),
    /// Gone: the disc tools are in the disc modules' own projects.
    #[command(hide = true)]
    Bluray(Gone),
    /// Gone: the disc tools are in the disc modules' own projects.
    #[command(hide = true)]
    Cd(Gone),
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
    /// A flag or variable sets the port, so the file can't.
    #[error("--listen or WITTY_LISTEN sets the port, and they outrank the config file. Change it there.")]
    PortSetElsewhere,
    /// The server can't start: what was wrong has been said, and the program ends with this code.
    #[error("")]
    Exit(i32),
    /// A command that has gone.
    #[error("{0}")]
    Gone(String),
    /// The system refused something.
    #[error("The system refused something the server needs: {0}")]
    System(#[from] std::io::Error),
}

impl Error {
    /// The exit code: 2 for a command that isn't there any more, as for a misspelt one, 1 otherwise.
    pub fn code(&self) -> u8 {
        match self {
            Error::Gone(_) => 2,
            Error::Exit(code) => u8::try_from(*code).unwrap_or(1),
            _ => 1,
        }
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
    /// Keeps the log going until the server ends.
    pub _log: wms_log::Log,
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
        Some(Command::Disc(_)) => return Err(gone::refuse("disc")),
        Some(Command::Dvd(_)) => return Err(gone::refuse("dvd")),
        Some(Command::Bluray(_)) => return Err(gone::refuse("bluray")),
        Some(Command::Cd(_)) => return Err(gone::refuse("cd")),
        // Writes the starter file where the config would be found, so it needs no config.
        Some(Command::Config(ConfigCommand::Init { portable })) => {
            config::init(*portable)?;
            return Ok(Outcome::Done);
        }
        _ => {}
    }
    let mut config = Config::load(options)?;
    // These only read or write the config file, so they work while the server runs.
    if let Some(Command::Config(command)) = command {
        command.run(&config)?;
        return Ok(Outcome::Done);
    }
    if let Some(Command::Health) = command {
        return match wms_instance::commands::run_health(config.listen) {
            0 => Ok(Outcome::Done),
            code => Err(Error::Exit(code)),
        };
    }
    // These read the database without opening it for writing, so they work beside a running server; what they change
    // waits for its next start.
    if let Some(Command::Backup(backup)) = command {
        let folders = backup_folders(&config);
        return exit(backup.run(&folders, env!("CARGO_PKG_VERSION")));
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
    let db = Db::open(&config.data_dir)?;
    match command {
        Some(Command::ResetTwoFactor { name }) => {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(account::reset_two_factor(db, name))?;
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
            let recorder = started.record(env!("CARGO_PKG_VERSION"), by)?;
            recorder.set_log_dir(&config.log_dir);
            recorder.log_start(env!("CARGO_PKG_VERSION"));
            let updating = Updating::prepare(&config, &recorder);
            Ok(Outcome::Serve(Box::new(Prepared { started, recorder, updating, config, db, _log: log })))
        }
    }
}

/// Claims the data folder for this server, and applies a move of it that was asked for last time. A move changes the
/// folder this run uses, and with it every folder that was inside it.
fn claim(config: &mut Config) -> Result<Box<wms_instance::start::Started>, Error> {
    let environment = wms_config::Environment::current();
    let point_at = |dir: &std::path::Path| {
        let pointer = wms_config::Pointer { data_dir: dir.to_path_buf(), choice: None, at: 0 };
        wms_config::write_pointer(&environment, pointer).map_err(std::io::Error::other)
    };
    let options = wms_instance::start::Options {
        data_dir: config.data_dir.clone(),
        listen: config.listen,
        restarted: config.started.restarted,
        watch_stdin: config.watch_stdin,
        point_at: &point_at,
        free_bytes: &|_| None,
        same_folder: &|a, b| a == b,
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

/// The folders a backup reads and writes.
fn backup_folders(config: &Config) -> wms_backup::Folders {
    let mut folders = wms_backup::Folders::new(config.data_dir.clone());
    folders.images = config.metadata_dir.clone();
    folders
}

/// What a reset starts over, and what it leaves alone.
fn reset_folders(config: &Config) -> wms_backup::reset::Folders {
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
