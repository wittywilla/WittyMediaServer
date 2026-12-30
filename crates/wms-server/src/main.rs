// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! WittyMediaServer.

use std::{net::SocketAddr, process::ExitCode};

mod commands;
mod library_host;
mod module_host;
mod public_relays;
#[cfg(windows)]
mod service;

use clap::Parser;
use commands::{Command, Outcome};
use wms_config::{Config, Options};
use wms_core::{Core, Db};
use wms_http::{App, Network};

/// WittyMediaServer: your films, series and music, on every screen at home.
#[derive(Debug, Parser)]
#[command(name = "wittymediaserver", version, disable_version_flag = true)]
struct Cli {
    /// Print the version.
    #[arg(short = 'v', long = "version", action = clap::ArgAction::Version)]
    _version: Option<bool>,
    #[command(flatten)]
    options: Options,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(transparent)]
    Command(#[from] commands::Error),
    #[error(transparent)]
    Core(#[from] wms_core::Error),
    #[error(transparent)]
    P2p(#[from] wms_p2p::Error),
    #[error(transparent)]
    Library(#[from] wms_library::Error),
    #[error("The server can't answer on {address}: {source}. Choose another with --listen.")]
    Listen { address: SocketAddr, source: std::io::Error },
    #[error("The system refused something the server needs: {0}")]
    System(#[from] std::io::Error),
}

impl Error {
    fn code(&self) -> u8 {
        match self {
            Error::Command(e) => e.code(),
            _ => 1,
        }
    }
}

/// The system's own allocator keeps the 19 MB of the last password it hashed for as long as the server runs.
#[cfg(target_os = "macos")]
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> ExitCode {
    // First: this program may have been started to put a module's in its box.
    wms_modules::run_if_asked();
    wms_media::child_shim::run_if_asked();
    // Or with an administrator's rights, only to list folders.
    wms_http::run_if_asked();
    // Removing the program, and securing the service's folder, are done before anything else is read or opened.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = wms_update::uninstall::intercept(&args) {
        return ExitCode::from(u8::try_from(code).unwrap_or(1));
    }
    // As a service, the service manager is told of a command line it can't use, so the service connects first.
    #[cfg(windows)]
    if std::env::args_os().nth(1).is_some_and(|first| first == "--windows-service") {
        return service::run();
    }
    let cli = Cli::parse();
    if cli.options.windows_service {
        eprintln!("--windows-service comes first, and only Windows' service manager gives it.");
        return ExitCode::from(2);
    }
    match run(cli) {
        Ok(Ended::Stopped) => ExitCode::SUCCESS,
        Ok(Ended::Updated) => {
            let var = |name: &str| std::env::var(name).ok();
            let supervision = wms_instance::restart::Supervision::detect(false, false, &var);
            let args: Vec<_> = std::env::args_os().skip(1).collect();
            match std::env::current_exe() {
                Ok(exe) => ExitCode::from(
                    u8::try_from(wms_instance::restart::relaunch(&supervision, &exe, &args)).unwrap_or(1),
                ),
                Err(_) => ExitCode::from(u8::try_from(wms_instance::EXIT_RESTART).unwrap_or(1)),
            }
        }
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
            ExitCode::from(error.code())
        }
    }
}

/// How the server ended.
enum Ended {
    Stopped,
    /// An administrator asked for a restart, so that a new port takes effect.
    Restart,
    /// The updater put new files in place: the program ends with the code that has the new version started.
    Updated,
}

/// Starts the server again, with what it was started with, once everything of the old one is closed. On Unix the
/// program replaces itself, keeping its process, so a service manager doesn't see it stop.
fn again() -> std::io::Result<()> {
    let program = std::env::current_exe()?;
    let mut command = std::process::Command::new(program);
    command.args(std::env::args_os().skip(1));
    // So that the new run knows to wait for the old one to let go of the data.
    command.env("WITTY_RESTARTED", "1");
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
    let Outcome::Serve(prepared) = commands::run(cli.command, cli.options)? else { return Ok(Ended::Stopped) };
    let commands::Prepared { started, recorder, updating, config, db, _log: kept } = *prepared;
    // A thread for each processor is more than this needs, and each costs memory. Threads for the database and for
    // hashing come and go.
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4));
    let ended = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .max_blocking_threads(16)
        .thread_stack_size(1 << 20)
        .thread_keep_alive(std::time::Duration::from_secs(5))
        .enable_all()
        .build()?
        .block_on(start(config, db, updating, &started, &recorder, &kept));
    recorder.log_stopping();
    if let Err(error) = &ended {
        recorder.stop_on_error("the server", error);
    }
    recorder.finish();
    // The folder is let go last, so that a server started again finds it free.
    drop(started);
    ended
}

async fn start(
    config: Config,
    db: Db,
    updating: Option<commands::Updating>,
    started: &wms_instance::start::Started,
    recorder: &wms_instance::RunRecorder,
    kept: &commands::Kept,
) -> Result<Ended, Error> {
    // Registered first, so that a stop asked for while the server starts isn't lost.
    let mut signals = wms_instance::signals::StopSignals::new(config.started.windows_service)?;
    // The database knows every area before anything is restored into it, whether or not the crate that keeps the area
    // has started yet.
    for area in commands::areas() {
        db.area(area).await.map_err(|e| std::io::Error::other(e.to_string()))?;
    }
    wms_core::follow_time_zone(&db).await.map_err(|e| std::io::Error::other(e.to_string()))?;
    // Backups: the schedule sleeps until a backup is due, and does nothing at all when there is none.
    let backups = wms_backup::Service::open(
        db.clone(),
        commands::backup_folders(&config),
        env!("CARGO_PKG_VERSION"),
        wms_backup::Rules::new(commands::backup_protected(&config)),
    )
    .await
    .map_err(|e| std::io::Error::other(e.to_string()))?;
    let schedule = tokio::spawn({
        let backups = backups.clone();
        async move { backups.serve().await }
    });
    let diag = commands::diag::start(&config, &db, kept).await;
    // Without them the server still runs: Settings says why modules aren't.
    let noted = db.clone();
    let knows = wms_modules::Knows::new(move |switches| {
        let db = noted.clone();
        async move { wms_core::know_module_switches(&db, switches).await.map_err(|e| e.to_string()) }
    });
    let setup = |launcher| wms_modules::Setup {
        launcher,
        knows: Some(knows),
        only_official: config.only_official_modules,
        local_store: config
            .local_module_store
            .clone()
            .map(|folder| wms_modules::LocalStore { folder, key: config.local_module_store_key.clone() }),
        no_forks: config.started.no_module_forks,
        tuner_commands: config.started.tuner_commands,
        custom_cores: config.gaming_custom_cores,
        gaming_testcore: config.started.gaming_testcore,
        tuner_files: config.tuner_files.clone(),
        tools: module_host::locate(&config).paths().map(|(name, at)| (name.to_owned(), at)).collect(),
        ..Default::default()
    };
    // Without the program that puts them in their boxes they don't run at all, rather than outside.
    let opened = match wms_modules::Launcher::here() {
        Ok(launcher) => {
            let (version, setup) = (env!("CARGO_PKG_VERSION"), setup(Some(launcher)));
            wms_modules::Modules::open_with(db.clone(), &config.data_dir, version, setup).await
        }
        Err(error) => Err(error.into()),
    };
    let modules = match opened {
        Ok(m) => Some(m),
        Err(error) => {
            tracing::error!(%error, "modules can't run");
            None
        }
    };
    let diagnoser = commands::diag::diagnoser(&config, &db, modules.clone());
    let core = Core::new(db.clone()).await?;
    // An import of an earlier server's data that was cut off is taken back before anything else.
    if core.upgrade_undo().await? {
        tracing::warn!("bringing over the earlier server's data was cut off; it was taken back and is offered again");
    }
    // What a setup left of its copy of the old data.
    let _ = std::fs::remove_dir_all(config.data_dir.join("from-go"));
    // Without the modules there is nothing to choose about them, and nobody is kept out.
    let choices = match modules.clone() {
        Some(m) => wms_modules::AfterUpdate::look(m)
            .await
            .inspect_err(|error| tracing::error!(%error, "what waits after an update couldn't be read"))
            .ok(),
        None => None,
    };
    if let Some(m) = &modules {
        module_host::listen(&core, m);
        m.set_low_power(core.settings().await?.playback.low_power);
    }
    // Private connections away from home stay idle, with no helper and no network, until the owner turns them on.
    let (helper_events, mut from_helper) = tokio::sync::mpsc::unbounded_channel();
    let helper = wms_p2p::ProcessHelper::new(None, helper_events);
    let p2p = wms_p2p::Service::start(db.clone(), std::sync::Arc::new(helper)).await?;
    // What the helper writes goes to the service, which only listens while the helper runs.
    tokio::spawn({
        let p2p = p2p.clone();
        async move {
            while let Some(event) = from_helper.recv().await {
                p2p.event(event).await;
            }
        }
    });
    let library = wms_library::Library::start(db.clone(), core.clone()).await?;
    library.keep_specials_in(&config.data_dir);
    let shares = wms_share::Shares::start(db.clone(), core.clone(), library.clone(), config.metadata_dir.clone())
        .await
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    // Without them the server still runs; the lyrics routes say they aren't available.
    let lyrics = match wms_http::lyrics_for_server(db.clone()).await {
        Ok(lyrics) => Some(lyrics),
        Err(error) => {
            tracing::error!(%error, "lyrics can't run");
            None
        }
    };
    let listen = |source| Error::Listen { address: config.listen, source };
    // After a move of the data folder, the port that answered while it was copied.
    let listener = match started.take_port() {
        Some(port) => tokio::net::TcpListener::from_std(port),
        None => wms_http::bind(config.listen),
    }
    .map_err(listen)?;
    let address = listener.local_addr()?;
    let mut looks_up = None;
    let pictures = config.data_dir.join("module-pictures");
    // Their covers are shown whether or not the modules themselves run.
    library.keep_module_pictures_in(pictures.clone());
    tokio::spawn({
        let library = library.clone();
        async move {
            loop {
                if let Err(error) = library.sweep_module_pictures().await {
                    tracing::warn!(%error, "old pictures of modules couldn't be looked over");
                }
                tokio::time::sleep(std::time::Duration::from_secs(24 * 60 * 60)).await;
            }
        }
    });
    if let Some(m) = &modules {
        let shelves =
            std::sync::Arc::new(library_host::Shelves::new(core.clone(), db.clone(), library.clone(), pictures));
        looks_up = Some(shelves.clone());
        let taken = m.set_library(shelves.clone()).and_then(|()| m.set_catalogue(shelves));
        taken.map_err(|e| std::io::Error::other(e.to_string()))?;
        let server = module_host::server(
            core.clone(),
            db.clone(),
            library.clone(),
            address,
            config.public_url.clone(),
            diag.clone(),
        );
        m.set_server(server).map_err(|e| std::io::Error::other(e.to_string()))?;
    }
    tracing::info!(%address, data = %config.data_dir.display(), version = env!("CARGO_PKG_VERSION"), "the server is up");
    if let Some(by) = config.started.by() {
        tracing::info!(by = by.describe(), "started");
    }
    if let Some(warning) = wms_config::Environment::current().user_warning(wms_config::ids()) {
        tracing::warn!("{warning}");
    }
    let setup_required = core.setup_required().await?;
    if setup_required && config.should_open_browser() {
        open_browser(address.port());
    }
    if setup_required {
        // Only on the screen and in a file in the data folder, never in the log: it lets whoever has it own the server.
        println!("This server isn't set up yet. From another computer, its setup code is {}", core.setup_code());
        match commands::keep_setup_code(&config.data_dir, core.setup_code()) {
            Ok(()) => println!("It is also in setup-code.txt in the data folder."),
            Err(error) => tracing::warn!(%error, "the setup code couldn't be written to the data folder"),
        }
        // Gone as soon as the first account exists. Asleep until then.
        tokio::spawn({
            let (core, folder) = (core.clone(), config.data_dir.clone());
            async move {
                core.wait_for_setup().await;
                commands::forget_setup_code(&folder);
            }
        });
    } else {
        commands::forget_setup_code(&config.data_dir);
    }
    // Says which port was used when the system chose it.
    println!("Listening on {address}");
    // The health answer gives this out, so that a program on this computer knows it found this server.
    let instance = started.instance_id().to_owned();
    let urls = vec![format!("http://127.0.0.1:{}", address.port())];
    if let Err(error) = started.publish(&wms_instance::PublishInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        urls,
        service: config.started.supervised,
    }) {
        tracing::warn!(%error, "programs on this computer won't find where the server answers");
    }
    // Found on the home network once the port is bound. It says goodbye when the server stops.
    let discovery =
        commands::areas::Discovery::start(&core, &db, config.listen, address.port(), core.server_id()).await;
    let notify = commands::areas::notifications(&db).await?;
    let remote = commands::areas::remote(&db, &config, address).await?;
    hide_stored_secrets(&db).await;
    // Sends on what is queued for administrators' channels; asleep while nothing is.
    let sending = tokio::spawn({
        let notify = notify.clone();
        async move { notify.run(std::future::pending()).await }
    });
    commands::areas::tell_of_backups(&db, &notify, &backups);
    // Looks at the drives once an hour, and tells the administrators of one that is nearly full.
    tokio::spawn({
        let (core, db, notify, data) = (core.clone(), db.clone(), notify.clone(), config.data_dir.clone());
        async move { commands::drives::watch(core, db, notify, data).await }
    });
    // Each person's mixes for the day, made in the night.
    tokio::spawn(commands::daily_mixes::watch(core.clone(), library.clone()));
    // Once a week, a letter for each person who chose it.
    tokio::spawn(commands::weekly::watch(core.clone(), library.clone(), notify.clone(), config.data_dir.clone()));
    p2p.set_http_port(address.port());
    p2p.set_port_override(config.p2p_port);
    tokio::spawn(public_relays::keep(p2p.clone()));
    match core.settings().await {
        Ok(settings) => p2p.resume(&settings.server_name).await,
        Err(error) => tracing::warn!(%error, "private connections couldn't read the server's name"),
    }
    commands::areas::left_behind(&db, &p2p, &notify).await;
    let jobs = tokio::spawn({
        let core = core.clone();
        async move { core.do_jobs().await }
    });
    let network = Network::new(address, config.set_by, config.file.clone());
    let restart = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // The checks sleep until due; the updater asks for a restart once new files are in place.
    let (checks, updater, updated) = match updating {
        Some(commands::Updating { updater, restarter }) => {
            match core.update_channel().await {
                Ok(channel) => updater.follow(channel),
                Err(error) => tracing::warn!(%error, "the channel chosen for the server's updates couldn't be read"),
            }
            // The setting is a flag the settings keep up to date: turning checks off needs no polling.
            let checks = tokio::spawn({
                let (updater, core, db, notify) = (updater.clone(), core.clone(), db.clone(), notify.clone());
                async move {
                    let found = |version: String| {
                        let (db, notify) = (db.clone(), notify.clone());
                        async move { commands::areas::newer_version(&db, &notify, &version).await }
                    };
                    updater.run(move || core.update_check_enabled(), found).await;
                }
            });
            (Some(checks), Some(updater), restarter)
        }
        None => (None, None, wms_instance::restart::Restarter::new()),
    };
    let watchdog = commands::watch::start(address, db.clone(), config.data_dir.join("crash"), kept.logger());
    let tray = tray_stop(config.watch_stdin, recorder.clone());
    let after_update = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop = {
        let (core, network, restart, recorder) = (core.clone(), network.clone(), restart.clone(), recorder.clone());
        let (updated, after_update) = (updated.clone(), after_update.clone());
        async move {
            tokio::select! {
                _ = signals.wait(&recorder) => wms_instance::signals::exit_on_second_interrupt(),
                reason = tray => tracing::info!(reason = reason.as_str(), "the tray app asked the server to stop"),
                () = updated.wait() => after_update.store(true, std::sync::atomic::Ordering::Relaxed),
                () = service_stop() => {
                    recorder.note_stop(wms_instance::StopReason::Service, "the Windows service manager", "");
                }
                (reason, what) = network.restart_asked() => {
                    let restarter = wms_instance::restart::Restarter::new();
                    restarter.request(&recorder, reason, what, "");
                    restart.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            // A stop while it isn't answering is very likely someone giving up on it, so that is written down.
            watchdog.stopping();
            watchdog.stop();
            // Live streams never finish by themselves, and the server waits for open requests.
            core.stop();
        }
    };
    // Asleep but for a look at the stores twice a day, and that only when modules are installed and looking is on.
    let looking = modules.clone().map(|m| {
        let core = core.clone();
        tokio::spawn(async move { m.look_after(move || core.update_check_enabled()).await })
    });
    // What modules ask to have done now and then; asleep until the next is due.
    let module_jobs = modules.clone().map(|m| tokio::spawn(wms_http::module_jobs::run(core.clone(), m)));
    let live = commands::features::Live::new(modules.clone(), Some(p2p.clone()));
    let doctor =
        wms_diag::doctor::Service::of_server(commands::doctor_settings(&config, address), std::sync::Arc::new(live));
    let counted = core.clone();
    let titles = library.clone();
    // One place says where FFmpeg is, for what it scans, plays and converts.
    let find = module_host::locate(&config);
    let (data_dir, metadata_dir) = (&config.data_dir, &config.metadata_dir);
    let scan = wms_http::Scan::for_server(core.clone(), library.clone(), data_dir, metadata_dir, find.clone()).await;
    if let Some(shelves) = &looks_up {
        shelves.look_again_with(scan.looking_again());
    }
    // On a small machine a scan gives way to a stream being converted. There are none until FFmpeg is found.
    let streams = std::sync::Arc::new(std::sync::OnceLock::<wms_play::hls::Sessions>::new());
    let converts = {
        let streams = std::sync::Arc::clone(&streams);
        move || streams.get().is_some_and(|s| s.active_count() > 0)
    };
    let (small, scan_waits, others) =
        (kept.pace.class() != wms_diag::pace::MachineClass::Roomy, converts.clone(), converts.clone());
    scan.give_busy(std::sync::Arc::new(move || small && scan_waits()));
    scan.give_alone(std::sync::Arc::new(move || small || others()));
    scan.give_notes(notify.notes().clone());
    if let Some(m) = &modules {
        m.tell_as(notify.notes());
    }
    if let Some(m) = &modules {
        backups.tell_modules(std::sync::Arc::new(library_host::Backups(m.clone())));
        let scans = std::sync::Arc::new(library_host::Scans(scan.scanner.clone()));
        m.set_scans(scans).map_err(|e| std::io::Error::other(e.to_string()))?;
    }
    let happens = library.events();
    let mornings = (core.clone(), library.clone());
    let mut app = App::new(core, library, config.metadata_dir.join("logos"), instance, network, scan)
        .setup_from_home(config.setup_from_home)
        .read_aloud_in(config.data_dir.join("read-aloud"))
        .backup(backups)
        .ffmpeg(find.clone())
        .diagnoser(diagnoser)
        .data_place(wms_http::DataPlace::new(&config))
        .from_old(config.data_dir.clone(), address.port())
        .allow_network_paths(config.allow_network_paths)
        .import_folders(config.import_folders.clone())
        .folder_picker(commands::pick_folder)
        .web_folder(config.dev.then(|| "web/dist-app".into()))
        .repair(doctor)
        .reset(commands::reset_folders(&config))
        .shares(shares);
    if commands::can_raise() {
        app = app.folder_rights(commands::raise_for_folders);
    }
    if let Some(m) = modules.clone() {
        // The files sent for modules' commands are read from the upload store.
        m.uploads(app.module_uploads());
        app = app.modules(m);
    }
    if let Some(lyrics) = lyrics {
        app = app.lyrics(lyrics);
    }
    app.enable_midi(config.cache_dir.join("midi"));
    if let Some(after) = choices {
        app = app.after_update(after);
    }
    if let Some(updater) = updater {
        app = app.updater(updater);
    }
    if let Some(diag) = diag {
        if let Some(m) = &modules {
            match diag.module_topics().await {
                Ok(on) => m.set_log_topics(on),
                Err(error) => tracing::warn!(%error, "which log topics of modules are on couldn't be read"),
            }
        }
        diag.keep_history();
        app = app.diag(diag);
    }
    let together = wms_together::Service::new(
        commands::areas::CoreSwitches { core: counted.clone(), db: db.clone() },
        wms_http::Titles(titles),
    );
    let together_tasks = together.start();
    remote.connections().set_total(usize::try_from(config.max_connections).unwrap_or(usize::MAX));
    let home = notify.home().clone();
    let (core, library) = mornings;
    tokio::spawn(commands::morning::watch(core, library, together.clone(), notify.clone()));
    let app = app.notify(notify).remote(remote.clone()).together(together).p2p(p2p.clone()).server_screens();
    // FFmpeg is looked for after the server is answering, so the start isn't kept waiting for programs to be run. Until
    // it is found, and without it, what a device can play as it is still plays; nothing is converted.
    // Karaoke needs to know whether there is FFmpeg, so it is set up once that has been looked for.
    let machine = wms_media::hw::Machine::current();
    let karaoke = {
        wms_http::KaraokeSetup {
            extras_dir: config.data_dir.join("media-extras"),
            work_dir: config.cache_dir.join("karaoke"),
            command: config.stem_separator.clone(),
            tools: None,
            machine: config.machine.unwrap_or(match machine.class {
                wms_media::hw::Class::Tiny => wms_config::MachineClass::Tiny,
                wms_media::hw::Class::Small => wms_config::MachineClass::Small,
                wms_media::hw::Class::Roomy => wms_config::MachineClass::Roomy,
            }),
            busy: std::sync::Arc::new(converts),
        }
    };
    let converting = tokio::spawn({
        let (app, modules) = (app.clone(), modules.clone());
        let (transcode_dir, max_transcodes) = (config.transcode_dir.clone(), config.max_transcodes as usize);
        async move {
            let found = match wms_media::Tools::locate(find).await {
                Ok(tools) => {
                    let burst = wms_play::hls::readrate_burst_supported(&tools.ffmpeg).await;
                    let playback = wms_http::Playback::new(tools.clone(), transcode_dir, max_transcodes);
                    app.enable_playback(playback.with_all_hardware().with_readrate_burst(burst));
                    if let Some(sessions) = app.conversions() {
                        let _ = streams.set(sessions);
                    }
                    // Modules' streams are made by the same engine.
                    if let (Some(m), Some(sessions)) = (&modules, app.conversions()) {
                        let shared = wms_modules::Transcoding { tools: tools.clone(), sessions };
                        if let Err(error) = m.set_transcoding(shared) {
                            tracing::error!(%error, "modules can't transcode");
                        }
                    }
                    Some(tools)
                }
                Err(error) => {
                    tracing::warn!(
                        %error,
                        "FFmpeg wasn't found, so video that a device can't play as it is can't be converted"
                    );
                    None
                }
            };
            app.enable_karaoke(wms_http::KaraokeSetup { tools: found, ..karaoke });
            app.karaoke_sweep().await;
            // Songs chosen to be ready to sing to, one after another while nobody plays anything.
            loop {
                let more = app.karaoke_ahead_step().await;
                tokio::time::sleep(std::time::Duration::from_secs(if more { 2 } else { 30 })).await;
            }
        }
    });
    let hearing = tokio::spawn(tell_home(home, app.playback_events()));
    let telling = modules.clone().map(|m| tokio::spawn(tell_modules(m, happens, app.playback_events())));
    let streamed = app.clone();
    let scanning = app.keep_scanning();
    let podcasts = tokio::spawn(app.clone().follow_podcasts());
    let downloads = tokio::spawn(app.clone().download_specials());
    let finding = tokio::spawn(app.clone().find_new_specials());
    let looking_after = app.clone();
    let looking_after_karaoke = app.clone();
    let stop = async move {
        stop.await;
        // A scan cut short by this carries on at the next start.
        looking_after.stop_scanning();
    };
    let limits = app.connections();
    wms_http::serve(listener, app.router(), limits, stop).await;
    scanning.abort();
    podcasts.abort();
    downloads.abort();
    finding.abort();
    converting.abort();
    hearing.abort();
    if let Some(telling) = telling {
        telling.abort();
    }
    looking_after_karaoke.stop_karaoke().await;
    if let Some(discovery) = discovery {
        discovery.stop().await;
    }
    // Closes the encrypted port, and takes back what the router was asked for.
    remote.stop().await;
    sending.abort();
    p2p.shutdown();
    jobs.abort();
    for task in together_tasks {
        task.abort();
    }
    for task in [looking, module_jobs].into_iter().flatten() {
        task.abort();
    }
    if let Some(m) = modules {
        m.stop().await;
    }
    if let Some(checks) = checks {
        checks.abort();
    }
    schedule.abort();
    // Screen time held in memory is written down, so a restart doesn't give it back.
    counted.flush_screen_time().await;
    streamed.save_statistics().await;
    if after_update.load(std::sync::atomic::Ordering::Relaxed) {
        tracing::info!("the server has stopped, to start the new version");
        return Ok(Ended::Updated);
    }
    if restart.load(std::sync::atomic::Ordering::Relaxed) {
        tracing::info!("the server has stopped, to start again");
        return Ok(Ended::Restart);
    }
    tracing::info!("the server has stopped");
    Ok(Ended::Stopped)
}

/// Where FFmpeg is looked for. A program named without a folder is found on the `PATH`.
fn ffmpeg(named: Option<&std::path::Path>) -> wms_media::Locate {
    let mut locate = wms_media::Locate::from_env();
    if let Some(named) = named {
        let bare = named.parent().is_some_and(|p| p.as_os_str().is_empty());
        let path = std::env::var_os("PATH").unwrap_or_default();
        let found = bare.then(|| std::env::split_paths(&path).map(|d| d.join(named)).find(|p| p.is_file()));
        locate.ffmpeg = Some(found.flatten().unwrap_or_else(|| named.to_path_buf()));
    }
    locate
}

/// Done when Windows' service manager asks the server to stop; never anywhere else.
async fn service_stop() {
    #[cfg(windows)]
    service::stop_asked().await;
    #[cfg(not(windows))]
    std::future::pending::<()>().await;
}

/// Done when the tray app that started the server asks it to stop, or goes away; never otherwise. A thread waits on
/// the read, so nothing polls.
async fn tray_stop(watch: bool, recorder: wms_instance::RunRecorder) -> wms_instance::StopReason {
    if !watch {
        return std::future::pending().await;
    }
    let (said, heard) = tokio::sync::oneshot::channel();
    wms_instance::signals::watch_stdin(recorder, move |reason| {
        let _ = said.send(reason);
    });
    match heard.await {
        Ok(reason) => reason,
        Err(_) => std::future::pending().await,
    }
}

/// Passes on to the modules what happens in the libraries and what people start and stop playing, as Module API 7's
/// events. Falling behind misses some, and never holds up a scan or a player.
async fn tell_modules(
    modules: wms_modules::Modules,
    mut library: tokio::sync::broadcast::Receiver<std::sync::Arc<wms_library::LibraryEvent>>,
    mut playing: tokio::sync::broadcast::Receiver<wms_http::PlaybackEvent>,
) {
    use tokio::sync::broadcast::error::RecvError;
    loop {
        let missed = tokio::select! {
            event = library.recv() => match event {
                Ok(event) => {
                    for (kind, data) in event.for_modules() {
                        modules.publish(kind, data);
                    }
                    continue;
                }
                Err(error) => error,
            },
            event = playing.recv() => match event {
                Ok(event) => {
                    let kind = if event.started { "playback.started" } else { "playback.stopped" };
                    let data = serde_json::json!({ "item": event.item.to_string(), "user": event.user.to_string() });
                    modules.publish(kind, data);
                    continue;
                }
                Err(error) => error,
            },
        };
        match missed {
            RecvError::Lagged(missed) => tracing::warn!(missed, "modules missed some events"),
            RecvError::Closed => return,
        }
    }
}

/// Passes on to home automation what starts and stops playing.
async fn tell_home(home: wms_notify::Home, mut playing: tokio::sync::broadcast::Receiver<wms_http::PlaybackEvent>) {
    use tokio::sync::broadcast::error::RecvError;
    loop {
        match playing.recv().await {
            Ok(wms_http::PlaybackEvent { started, item, session, play, .. }) => home.heard(if started {
                wms_notify::Heard::Starts { play, session, item }
            } else {
                wms_notify::Heard::Stops { play }
            }),
            Err(RecvError::Lagged(missed)) => tracing::warn!(missed, "home automation missed some events"),
            Err(RecvError::Closed) => return,
        }
    }
}

/// Opens the setup page in the person's browser. A failure is only a missing convenience.
fn open_browser(port: u16) {
    let url = format!("http://localhost:{port}/");
    let mut command = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/c", "start", ""]).arg(&url);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(&url);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(&url);
        c
    };
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    // Waited for on a thread of its own, so that it doesn't stay behind as a zombie until the server ends.
    let spawned = std::thread::Builder::new().name("open-browser".into()).spawn(move || {
        if let Err(error) = command.status() {
            tracing::debug!(%error, "no browser could be opened");
        }
    });
    if let Err(error) = spawned {
        tracing::debug!(%error, "no browser could be opened");
    }
}

/// Keeps the secrets stored outside the settings out of the log: channels' signing secrets, two-factor seeds and a
/// transcode manager's key.
async fn hide_stored_secrets(db: &Db) {
    let read = db.read(|c| {
        let sql = "SELECT webhook_secret FROM notify_channels
                   UNION ALL SELECT totp_secret FROM accounts WHERE totp_secret IS NOT NULL
                   UNION ALL SELECT api_key FROM convert_manager
                   UNION ALL SELECT secret FROM notify_home";
        let mut q = c.prepare(sql)?;
        for secret in q.query_map([], |r| r.get::<_, String>(0))? {
            wms_log::redact::hold_secret(&secret?);
        }
        Ok::<_, wms_db::Error>(())
    });
    if let Err(error) = read.await {
        tracing::warn!(%error, "the stored secrets can't be read, to keep them out of the log");
    }
}
