// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The program's commands. `wittymediaserver help` lists them from the `Command` enum, so a command another area adds
//! goes in three places: a file here (or a new function in one), a variant in `Command` with a doc comment (its line in
//! the list), and an arm in `run` below. `main.rs` only parses and calls `run`.

mod account;
mod config;
mod gone;

use wms_config::{Config, Options};
use wms_core::Db;

pub use config::ConfigCommand;
pub use gone::Gone;

/// Every command.
#[derive(Debug, clap::Subcommand)]
pub enum Command {
    /// Start the server. This is what happens with no command; the flags work with it too.
    Serve,
    /// Print the version.
    Version,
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
        if matches!(self, Error::Gone(_)) { 2 } else { 1 }
    }
}

/// What a server needs to run: everything is decided and open.
pub struct Prepared {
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
    let config = Config::load(options)?;
    // These only read or write the config file, so they work while the server runs.
    if let Some(Command::Config(command)) = command {
        command.run(&config)?;
        return Ok(Outcome::Done);
    }
    // First: the log goes in this folder, so it has to be ours, and closed to other accounts.
    wms_db::prepare_folder(&config.data_dir)?;
    config.make_folders()?;
    let log = wms_log::start(&config.log_dir, &config.log_level)?;
    let db = Db::open(&config.data_dir)?;
    match command {
        Some(Command::ResetTwoFactor { name }) => {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(account::reset_two_factor(db, name))?;
            Ok(Outcome::Done)
        }
        _ => Ok(Outcome::Serve(Box::new(Prepared { config, db, _log: log }))),
    }
}
