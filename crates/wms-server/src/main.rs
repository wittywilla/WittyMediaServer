// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! WittyMediaServer.

use std::{net::SocketAddr, process::ExitCode};

use clap::Parser;
use wms_config::{Config, Options};
use wms_core::{Core, Db};
use wms_http::{App, Network};

/// WittyMediaServer: your films, series and music, on every screen at home.
#[derive(Debug, Parser)]
#[command(name = "wittymediaserver", version)]
struct Cli {
    #[command(flatten)]
    options: Options,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, clap::Subcommand)]
enum Command {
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
}

#[derive(Debug, clap::Subcommand)]
enum ConfigCommand {
    /// Show the config file, the folders and the port, and what set each.
    Path,
    /// Show the port, or choose one for the next start: it goes in the config file.
    Port {
        /// From 1 to 65535.
        port: Option<u16>,
    },
}

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(transparent)]
    Config(#[from] wms_config::Error),
    #[error(transparent)]
    Log(#[from] wms_log::Error),
    #[error(transparent)]
    Database(#[from] wms_db::Error),
    #[error(transparent)]
    Core(#[from] wms_core::Error),
    #[error("The server can't answer on {address}: {source}. Choose another with --listen.")]
    Listen { address: SocketAddr, source: std::io::Error },
    #[error("No account is called {0}.")]
    NoAccount(String),
    #[error(transparent)]
    Port(#[from] wms_config::PortProblem),
    #[error("--listen or WITTY_LISTEN sets the port, and they outrank the config file. Change it there.")]
    PortSetElsewhere,
    #[error("The system refused something the server needs: {0}")]
    System(#[from] std::io::Error),
}

/// The system's own allocator keeps the 19 MB of the last password it hashed for as long as the server runs.
#[cfg(target_os = "macos")]
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> ExitCode {
    wms_media::child_shim::run_if_asked();
    match run(Cli::parse()) {
        Ok(Ended::Stopped) => ExitCode::SUCCESS,
        Ok(Ended::Restart) => match again() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("The server couldn't start again: {error}");
                ExitCode::FAILURE
            }
        },
        Err(error) => {
            // On the screen too: logging may not have started, and a service manager shows this.
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// How the server ended.
enum Ended {
    Stopped,
    /// An administrator asked for a restart, so that a new port takes effect.
    Restart,
}

/// Starts the server again, with what it was started with, once everything of the old one is closed. On Unix the
/// program replaces itself, keeping its process, so a service manager doesn't see it stop.
fn again() -> std::io::Result<()> {
    let program = std::env::current_exe()?;
    let mut command = std::process::Command::new(program);
    command.args(std::env::args_os().skip(1));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(command.exec())
    }
    #[cfg(not(unix))]
    {
        command.spawn().map(drop)
    }
}

fn run(cli: Cli) -> Result<Ended, Error> {
    let config = Config::load(cli.options)?;
    // These only read or write the config file, so they work while the server runs.
    if let Some(Command::Config(command)) = cli.command {
        command.run(&config)?;
        return Ok(Ended::Stopped);
    }
    // First: the log goes in this folder, so it has to be ours, and closed to other accounts.
    wms_db::prepare_folder(&config.data_dir)?;
    let _log = wms_log::start(&config.log_dir, &config.log_level)?;
    let db = Db::open(&config.data_dir)?;
    if let Some(command) = cli.command {
        tokio::runtime::Builder::new_current_thread().build()?.block_on(command.run(db))?;
        return Ok(Ended::Stopped);
    }
    // A thread for each processor is more than this needs, and each costs memory. Threads for the database and for
    // hashing come and go.
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4));
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .max_blocking_threads(16)
        .thread_stack_size(1 << 20)
        .thread_keep_alive(std::time::Duration::from_secs(5))
        .enable_all()
        .build()?
        .block_on(start(config, db))
}

impl ConfigCommand {
    fn run(self, config: &Config) -> Result<(), Error> {
        let set_by = match config.set_by {
            wms_config::SetBy::Default => "nothing sets it, so it's the usual one".to_owned(),
            wms_config::SetBy::File => format!("set in {}", config.file.display()),
            wms_config::SetBy::Command => "set by --listen or WITTY_LISTEN".to_owned(),
        };
        match self {
            ConfigCommand::Path => {
                let file = if config.file.exists() { "" } else { " (not there: everything is as usual)" };
                println!("Config file: {}{file}", config.file.display());
                println!("Data folder: {}", config.data_dir.display());
                println!("Logs:        {}", config.log_dir.display());
                println!("Port:        {} ({set_by})", config.listen.port());
            }
            ConfigCommand::Port { port: None } => println!("{} ({set_by})", config.listen.port()),
            ConfigCommand::Port { port: Some(port) } => {
                if config.set_by == wms_config::SetBy::Command {
                    return Err(Error::PortSetElsewhere);
                }
                // The port it's on now may be busy with this very server.
                if port != config.listen.port() {
                    wms_config::check_port(config.listen, port)?;
                }
                wms_config::save_port(&config.file, config.listen, port)?;
                println!("Saved in {}. The server answers on port {port} from its next start.", config.file.display());
            }
        }
        Ok(())
    }
}

impl Command {
    async fn run(self, db: Db) -> Result<(), Error> {
        match self {
            // Done before the database is opened.
            Command::Config(_) => Ok(()),
            Command::ResetTwoFactor { name } => {
                let shown = name.clone();
                match db.write(move |tx| wms_core::reset_two_factor_by_name(tx, &name)).await {
                    Err(wms_core::Error::NotFound) => return Err(Error::NoAccount(shown)),
                    other => other?,
                }
                tracing::warn!(account = %shown, "two-factor sign-in was reset on the server's computer");
                println!("Two-factor sign-in is off for {shown}, and it's signed out everywhere.");
                Ok(())
            }
        }
    }
}

async fn start(config: Config, db: Db) -> Result<Ended, Error> {
    let core = Core::new(db).await?;
    let listen = |source| Error::Listen { address: config.listen, source };
    let listener = wms_http::bind(config.listen).map_err(listen)?;
    let address = listener.local_addr()?;
    tracing::info!(%address, data = %config.data_dir.display(), version = env!("CARGO_PKG_VERSION"), "the server is up");
    if core.setup_required().await? {
        // Only on the screen, never in the log: it lets whoever has it own the server.
        println!("This server isn't set up yet. From another computer, its setup code is {}", core.setup_code());
    }
    // Says which port was used when the system chose it.
    println!("Listening on {address}");
    let instance = format!("{:016x}", std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), address));
    let jobs = tokio::spawn({
        let core = core.clone();
        async move { core.do_jobs().await }
    });
    let network = Network::new(address, config.set_by, config.file.clone());
    let restart = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop = {
        let (core, network, restart) = (core.clone(), network.clone(), restart.clone());
        async move {
            tokio::select! {
                () = stopped() => {}
                () = network.restart_asked() => restart.store(true, std::sync::atomic::Ordering::Relaxed),
            }
            // Live streams never finish by themselves, and the server waits for open requests.
            core.stop();
        }
    };
    let counted = core.clone();
    wms_http::serve(listener, App::new(core, instance, network).router(), stop).await;
    jobs.abort();
    // Screen time held in memory is written down, so a restart doesn't give it back.
    counted.flush_screen_time().await;
    if restart.load(std::sync::atomic::Ordering::Relaxed) {
        tracing::info!("the server has stopped, to start again");
        return Ok(Ended::Restart);
    }
    tracing::info!("the server has stopped");
    Ok(Ended::Stopped)
}

/// Done when someone asks the server to stop.
async fn stopped() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let Ok(mut terminate) = signal(SignalKind::terminate()) else {
            let _ = tokio::signal::ctrl_c().await;
            return;
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
