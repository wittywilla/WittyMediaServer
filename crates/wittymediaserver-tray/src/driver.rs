// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Does what [`Machine`] says. It owns the machine, starts and stops the server, asks it whether it answers, and tells
//! the window code (anything that implements [`Ui`]) what to show. It never loops by itself: it handles one event at a
//! time, and the threads it starts all block (on the server's end, on a timer, on the next question's time).

use std::{
    ffi::OsString,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use clap::Parser;
use wms_config::{Config, Options};
use wms_instance::Instance;

use crate::{
    another, autostart, desktop,
    launcher::{self, Post, Running, Start, Starts},
    machine::{Effect, Event, Machine, Place, PollSpec, Probe},
    menu::Model,
    output::{self, ServerOutput},
    probe, single,
    stop::StopReason,
};

/// What the app is given.
#[derive(Debug, Parser)]
#[command(name = "wittymediaserver-tray", version, about = "The tray and menu-bar app for WittyMediaServer")]
pub struct Cli {
    /// The flags the server takes too: they're passed on to it.
    #[command(flatten)]
    pub options: Options,
    /// Open the app without starting the server.
    #[arg(long)]
    pub no_autostart: bool,
}

impl Cli {
    /// The options again: they're read each time the server starts, as the port or folder may have been changed.
    fn options(&self) -> Options {
        Options {
            config: self.options.config.clone(),
            data_dir: self.options.data_dir.clone(),
            listen: self.options.listen.clone(),
            log_dir: self.options.log_dir.clone(),
            log_level: self.options.log_level.clone(),
            ..Options::default()
        }
    }

    /// The flags to give the server: only those the app was given. Its own files decide the rest.
    pub fn server_args(&self) -> Vec<OsString> {
        let mut args: Vec<OsString> = Vec::new();
        let mut flag = |name: &str, value: Option<OsString>| {
            if let Some(v) = value {
                args.push(name.into());
                args.push(v);
            }
        };
        flag("--config", self.options.config.clone().map(Into::into));
        flag("--data", self.options.data_dir.clone().map(Into::into));
        flag("--listen", self.options.listen.clone().map(Into::into));
        flag("--log-dir", self.options.log_dir.clone().map(Into::into));
        flag("--log", self.options.log_level.clone().map(Into::into));
        args
    }

    /// Where the server will be, and where its files are.
    pub fn place(&self) -> Result<Place, wms_config::Error> {
        Ok(place_of(&self.config()?))
    }

    pub(crate) fn config(&self) -> Result<Config, wms_config::Error> {
        Config::load(self.options())
    }
}

/// The address a browser on this computer opens for a server that listens here.
pub fn listen_url(listen: std::net::SocketAddr) -> String {
    let ip = listen.ip();
    if ip.is_unspecified() {
        format!("http://localhost:{}", listen.port())
    } else {
        match ip {
            std::net::IpAddr::V6(v6) => format!("http://[{v6}]:{}", listen.port()),
            std::net::IpAddr::V4(v4) => format!("http://{v4}:{}", listen.port()),
        }
    }
}

fn place_of(config: &Config) -> Place {
    Place {
        url: listen_url(config.listen),
        data_dir: config.data_dir.clone(),
        log_file: config.log_dir.join("console.log"),
    }
}

/// What the window code does.
pub trait Ui {
    /// Draws the menu, the icon and the tooltip. Called after every event; it's up to the window code to skip a
    /// redraw when nothing changed.
    fn show(&mut self, model: &Model);
    /// Closes the app.
    fn quit(&mut self);
}

/// The tray app, apart from its windows.
pub struct Driver<U: Ui> {
    machine: Machine,
    ui: U,
    cli: Arc<Cli>,
    post: Post,
    server: Arc<Mutex<Option<Arc<Running>>>>,
    poller: Option<mpsc::Sender<PollSpec>>,
    tray_exe: Option<PathBuf>,
    starts: Starts,
}

impl<U: Ui> Driver<U> {
    /// A driver for this window code. `post` is how events from other threads reach [`Driver::handle`].
    pub fn new(cli: Cli, version: &str, ui: U, post: Post) -> Result<Driver<U>, wms_config::Error> {
        let place = cli.place()?;
        let mut machine = Machine::new(version, place, autostart::enabled());
        if std::env::var_os(single::TAKES_OVER).is_some() {
            machine.takes_over();
        }
        Ok(Driver {
            machine,
            ui,
            cli: Arc::new(cli),
            post,
            server: Arc::new(Mutex::new(None)),
            poller: None,
            tray_exe: std::env::current_exe().ok(),
            starts: Starts::default(),
        })
    }

    /// Whether the server should be started when the app opens.
    pub fn start_on_open(&self) -> bool {
        !self.cli.no_autostart
    }

    /// The window code, for the code that owns it.
    pub fn ui(&mut self) -> &mut U {
        &mut self.ui
    }

    /// Takes in an event and does what follows from it.
    pub fn handle(&mut self, event: Event) {
        for effect in self.machine.handle(event) {
            self.run(effect);
        }
    }

    /// Stops the server this app started and waits for it, for when the desktop closes the app without Quit.
    pub fn shutdown(&mut self, reason: StopReason) {
        let running = self.server.lock().ok().and_then(|mut s| s.take());
        if let Some(running) = running.filter(|r| !r.ended()) {
            running.stop(reason);
        }
    }

    fn run(&mut self, effect: Effect) {
        match effect {
            Effect::Redraw => self.ui.show(&self.machine.model()),
            Effect::Quit => self.ui.quit(),
            Effect::OpenUrl(url) => {
                let _ = desktop::open_url(&url);
            }
            Effect::OpenFolder(dir) => {
                let _ = desktop::open_folder(&dir);
            }
            Effect::OpenFile(file) => {
                let _ = desktop::open_file(&file);
            }
            Effect::SetAutostart(on) => {
                let _ = autostart::set(on);
                (self.post)(Event::AutostartIs(autostart::enabled()));
            }
            Effect::After(wait) => {
                let post = self.post.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(wait);
                    post(Event::RestartDue);
                });
            }
            Effect::Dialog { title, text } => {
                std::thread::spawn(move || {
                    let _ = desktop::ask(&title, &text, &["OK"]);
                });
            }
            Effect::RelaunchTray => self.relaunch(),
            Effect::StartAnother { folder, port } => {
                if let Err(e) = start_another(&self.cli, self.tray_exe.as_deref(), &folder, port) {
                    let text = format!("The second server in {} couldn't be started: {e}", folder.display());
                    let _ = desktop::ask("Start another server", &text, &["OK"]);
                }
            }
            Effect::Poll(spec) => self.poll(spec),
            Effect::Stop { serial: _, reason } => {
                let running = self.server.lock().ok().and_then(|s| s.clone());
                if let Some(running) = running {
                    std::thread::spawn(move || running.stop(reason));
                }
            }
            Effect::Spawn { serial, after_crash } => self.spawn(serial, after_crash),
        }
    }

    fn relaunch(&self) {
        let Some(exe) = &self.tray_exe else { return };
        let args = std::env::args_os().skip(1).filter(|a| a != "--no-autostart");
        let _ = std::process::Command::new(exe).args(args).env(single::TAKES_OVER, "1").spawn();
    }

    fn spawn(&mut self, serial: u64, after_crash: bool) {
        if !self.starts.allow(Instant::now()) {
            let (place, error) = (self.machine.place().clone(), TOO_OFTEN.to_owned());
            return (self.post)(Event::SpawnFailed { serial, place, error });
        }
        let (cli, post, slot, exe) = (
            self.cli.clone(),
            self.post.clone(),
            self.server.clone(),
            launcher::find_server(self.tray_exe.as_deref(), std::env::var_os("PATH")),
        );
        let fallback = self.machine.place().clone();
        std::thread::spawn(move || {
            // The port may have been changed in Settings or the config file since the last start, and the data
            // folder moved.
            let (place, listen) = match cli.config() {
                Ok(config) => (place_of(&config), config.listen),
                Err(e) => return post(Event::SpawnFailed { serial, place: fallback, error: e.to_string() }),
            };
            // The first start of the app, by a person: they're asked what to do about a server that has the folder. A
            // background service is what this app is for showing.
            if serial == 1 && Instance::held(&place.data_dir) && !desktop::headless() {
                let running = wms_instance::probe::find(&place.data_dir, FIND);
                if running.answering && !running.info.service {
                    let mut dialogs = another::Dialogs { listen };
                    let choice = another::decide(&mut dialogs, &running, &place.data_dir);
                    return post(Event::Chose { place: Place { url: running.url, ..place }, choice });
                }
            }
            if let Some(url) = answering(&place) {
                // A server already answers, a background service most likely: shown, not started again.
                return post(Event::Attached { place: Place { url, ..place } });
            }
            if Instance::held(&place.data_dir) {
                // Another server has the data folder and hasn't said where it is yet.
                let url = Instance::read_info(&place.data_dir)
                    .ok()
                    .and_then(|i| i.urls.into_iter().next())
                    .unwrap_or_else(|| place.url.clone());
                return post(Event::Attached { place: Place { url, ..place } });
            }
            let log = match ServerOutput::open(&place.log_file, output::LIMIT) {
                Ok(log) => Arc::new(log),
                Err(e) => {
                    let error = format!("The log file {} couldn't be opened: {e}", place.log_file.display());
                    return post(Event::SpawnFailed { serial, place, error });
                }
            };
            let start = Start { exe: exe.clone(), args: cli.server_args(), after_crash, serial };
            match launcher::spawn(start, log, post.clone()) {
                Ok(running) => {
                    if let Ok(mut s) = slot.lock() {
                        *s = Some(running);
                    }
                    post(Event::Started { serial, place });
                }
                Err(e) => {
                    let error = format!("The server program {} couldn't be started: {e}", exe.display());
                    post(Event::SpawnFailed { serial, place, error });
                }
            }
        });
    }

    fn poll(&mut self, spec: PollSpec) {
        if self.poller.is_none() {
            let (tx, rx) = mpsc::channel();
            let (post, dir) = (self.post.clone(), self.machine.place().data_dir.clone());
            std::thread::spawn(move || poller(rx, post, dir));
            self.poller = Some(tx);
        }
        if let Some(tx) = &self.poller {
            let _ = tx.send(spec);
        }
    }
}

/// Where a server already answers: at the address this app would use, or at one `instance.json` names.
fn answering(place: &Place) -> Option<String> {
    if probe::health(&place.url).is_some() {
        return Some(place.url.clone());
    }
    probe::first_url(&place.data_dir)
}

/// How long a server that has the data folder is given to say where it is, with someone waiting.
const FIND: Duration = Duration::from_secs(3);

/// Said when the server isn't started once more.
const TOO_OFTEN: &str = "The server was started three times within a minute, so it isn't started again by itself. Wait a minute, then choose Start server.";

/// Starts this app again for a second server, which is told only where its own config file is: the flags and
/// variables this one was given are the first server's.
pub(crate) fn start_another(
    cli: &Cli,
    exe: Option<&std::path::Path>,
    folder: &std::path::Path,
    port: u16,
) -> std::io::Result<()> {
    let config = cli.config().map_err(std::io::Error::other)?;
    let file = another::prepare(folder, std::net::SocketAddr::new(config.listen.ip(), port))?;
    let exe = exe.ok_or_else(|| std::io::Error::other("the app can't find itself"))?;
    second_command(exe, &file).spawn().map(drop)
}

/// The app, started for a second server.
fn second_command(exe: &std::path::Path, config: &std::path::Path) -> std::process::Command {
    let mut command = std::process::Command::new(exe);
    command.arg("--config").arg(config).env_remove(single::TAKES_OVER);
    for name in another::FIRST_SERVERS {
        command.env_remove(name);
    }
    command
}

/// How often at most remote access is asked about.
const REMOTE_EVERY: Duration = Duration::from_secs(30);

/// Asks the server whether it answers, every so often, and sleeps in between: it wakes for a new instruction or a
/// due question, at no other time.
fn poller(rx: mpsc::Receiver<PollSpec>, post: Post, data_dir: PathBuf) {
    let mut spec = PollSpec { mode: crate::machine::PollMode::Off, url: String::new() };
    let mut remote_asked: Option<Instant> = None;
    loop {
        let message = match spec.mode.every() {
            None => rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
            Some(every) => rx.recv_timeout(every),
        };
        match message {
            Ok(next) => {
                if next.mode == crate::machine::PollMode::Off {
                    remote_asked = None;
                }
                spec = next;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let due = remote_asked.is_none_or(|t| t.elapsed() >= REMOTE_EVERY);
                let mut found = probe::check(&spec.url, due);
                if !found.ok {
                    remote_asked = None;
                    found = Probe { found_url: probe::first_url(&data_dir).filter(|u| *u != spec.url), ..found };
                } else if due {
                    remote_asked = Some(Instant::now());
                }
                post(Event::Health(found));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::menu::Row;

    #[cfg(unix)]
    #[derive(Default)]
    struct Fake {
        models: Vec<Model>,
        quit: bool,
    }
    #[cfg(unix)]
    impl Ui for Fake {
        fn show(&mut self, model: &Model) {
            self.models.push(model.clone());
        }
        fn quit(&mut self) {
            self.quit = true;
        }
    }

    fn cli(args: &[&str]) -> Cli {
        Cli::try_parse_from(std::iter::once("wittymediaserver-tray").chain(args.iter().copied())).unwrap()
    }

    #[test]
    fn the_flag_to_open_without_starting_is_read() {
        assert!(cli(&["--no-autostart"]).no_autostart);
        assert!(!cli(&[]).no_autostart);
    }

    #[test]
    fn only_the_flags_the_app_was_given_go_to_the_server() {
        assert!(cli(&["--no-autostart"]).server_args().is_empty());
        let args = cli(&["--data", "/d", "--listen", "127.0.0.1:9800", "--no-autostart"]).server_args();
        assert_eq!(args, ["--data", "/d", "--listen", "127.0.0.1:9800"].map(OsString::from));
    }

    #[test]
    fn the_address_to_open_is_localhost_for_a_server_that_listens_everywhere() {
        let url = |s: &str| listen_url(s.parse().unwrap());
        assert_eq!(url("[::]:9797"), "http://localhost:9797");
        assert_eq!(url("0.0.0.0:9797"), "http://localhost:9797");
        assert_eq!(url("127.0.0.1:9800"), "http://127.0.0.1:9800");
        assert_eq!(url("[::1]:9800"), "http://[::1]:9800");
    }

    #[test]
    fn the_place_comes_from_the_options() {
        let dir = tempfile::tempdir().unwrap();
        let p = cli(&["--data", dir.path().to_str().unwrap(), "--listen", "127.0.0.1:9811"]).place().unwrap();
        assert_eq!(p.url, "http://127.0.0.1:9811");
        assert_eq!(p.log_file, dir.path().join("logs").join("console.log"));
        assert!(cli(&["--listen", "nonsense", "--data", "/tmp"]).place().is_err());
    }

    /// The whole thing with a fake health address: the app finds a server answering, shows it as started outside,
    /// and quits without stopping it.
    #[cfg(unix)]
    #[test]
    fn a_server_that_already_answers_is_shown_and_left_running() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let said = dir.path().join("said");
        // The stand-in server program, found beside the "app".
        let bin = tempfile::tempdir().unwrap();
        let exe = bin.path().join("wittymediaserver");
        std::fs::write(&exe, format!("#!/bin/sh\necho started\ncat > '{}'\n", said.display())).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let health = probe::fake::serve(vec![(wms_instance::HEALTH_PATH, 200, r#"{"ok":true}"#.into())], false);
        let listen = health.trim_start_matches("http://").to_owned();

        let tray_exe_dir = bin.path().to_owned();

        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let post: Post = Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        });
        let args = cli(&["--data", dir.path().to_str().unwrap(), "--listen", &listen]);
        let mut driver = Driver::new(args, "0.10.0-test", Fake::default(), post).unwrap();
        driver.tray_exe = Some(tray_exe_dir.join("wittymediaserver-tray"));
        driver.handle(Event::Boot { start: driver.start_on_open() });

        let pump = |driver: &mut Driver<Fake>, until: &dyn Fn(&Driver<Fake>) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !until(driver) {
                let left = deadline.saturating_duration_since(Instant::now());
                assert!(!left.is_zero(), "timed out");
                driver.handle(rx.recv_timeout(left).expect("an event"));
            }
        };
        // The fake health address answers at once, so the app attaches to it rather than starting a second server.
        pump(&mut driver, &|d| d.machine.view().phase != crate::menu::Phase::Starting);
        assert!(matches!(driver.machine.view().phase, crate::menu::Phase::Outside { .. }));
        driver.handle(Event::Menu(crate::menu::Item::Quit));
        assert!(driver.ui.quit);
        let last = driver.ui.models.last().unwrap();
        assert!(
            matches!(&last.rows[0], Row::Status(s) if s.contains("started outside this app")),
            "{:?}",
            last.rows[0]
        );
    }

    #[test]
    fn a_second_server_is_told_only_of_its_own_config() {
        let c = second_command("/app/tray".as_ref(), "/two/config.toml".as_ref());
        assert_eq!(c.get_args().collect::<Vec<_>>(), ["--config", "/two/config.toml"]);
        let gone: Vec<_> = c.get_envs().filter(|(_, v)| v.is_none()).map(|(k, _)| k.to_owned()).collect();
        assert!(another::FIRST_SERVERS.iter().all(|n| gone.iter().any(|g| g == n)));
    }
}
