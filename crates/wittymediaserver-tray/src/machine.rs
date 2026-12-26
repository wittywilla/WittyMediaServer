// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the tray app decides, with nothing in it that touches the system: events go in (a menu choice, the server
//! ending, an answer to a health check) and a list of effects comes out (start the server, stop it with this reason,
//! open this page). The shell in [`crate::driver`] does the effects. That keeps every rule here, and tested here:
//! start, stop, restart, quit, a server that crashes, one that keeps crashing, one that was started by somebody else.

use std::{path::PathBuf, time::Duration};

use crate::{
    another::Choice,
    menu::{self, Item, Model, Phase, Remote, View},
    stop::StopReason,
};

/// How soon a server that crashed is started again.
pub const RESTART_AFTER: Duration = Duration::from_secs(3);
/// A run that ends sooner than this counts as a failure to start.
pub const QUICK: Duration = Duration::from_secs(10);
/// This many failures to start in a row, and the app gives up.
pub const GIVE_UP_AFTER: u32 = 3;
/// The exit code of a server that found another one using its data folder.
pub const EXIT_RUNNING: i32 = 3;
/// The exit code of a server that installed an update and asks to be started again.
pub const EXIT_RESTART: i32 = 75;

/// Where the server this app shows is, and where its files are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// Its address, such as `http://localhost:9797`.
    pub url: String,
    /// Its data folder.
    pub data_dir: PathBuf,
    /// Its log file.
    pub log_file: PathBuf,
}

/// How often to ask the server whether it answers. Never fast: a server that answers is asked every half minute, and
/// one starting every two seconds for as long as it takes to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollMode {
    /// Not at all: there's nothing to ask.
    Off,
    /// A server this app just started.
    Starting,
    /// A server that was answering and isn't, or one started outside this app that isn't.
    Watching,
    /// A server that answers.
    Healthy,
}

impl PollMode {
    /// The time between two questions, or none for [`PollMode::Off`].
    pub fn every(self) -> Option<Duration> {
        match self {
            PollMode::Off => None,
            PollMode::Starting => Some(Duration::from_secs(2)),
            PollMode::Watching => Some(Duration::from_secs(10)),
            PollMode::Healthy => Some(Duration::from_secs(30)),
        }
    }
}

/// What to ask, and how often.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollSpec {
    /// How often.
    pub mode: PollMode,
    /// Where.
    pub url: String,
}

/// What one health check found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Probe {
    /// The server answered.
    pub ok: bool,
    /// A newer version it found, as it said it.
    pub update: Option<String>,
    /// How remote access stands, when this check asked: `Some(None)` means it asked and got nothing.
    pub remote: Option<Option<Remote>>,
    /// Where a server started outside this app turned up, when it isn't where it was.
    pub found_url: Option<String>,
}

/// How a server ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    /// Its exit code, when it had one.
    pub code: Option<i32>,
    /// Whether that is success.
    pub success: bool,
    /// How long it ran.
    pub uptime: Duration,
    /// The last thing it said in its log, for the status line.
    pub last_line: String,
}

/// What happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The app opened. `start` is false with `--no-autostart`.
    Boot {
        /// Whether to start the server.
        start: bool,
    },
    /// A row of the menu was chosen.
    Menu(Item),
    /// The server this app asked for is running.
    Started {
        /// Which start it was.
        serial: u64,
        /// Where it is.
        place: Place,
    },
    /// A server already answers, so none was started: it's shown.
    Attached {
        /// Where it is.
        place: Place,
    },
    /// A server had the data folder already, and the person said what to do about it.
    Chose {
        /// Where the running server is.
        place: Place,
        /// What they chose.
        choice: Choice,
    },
    /// The server couldn't be started.
    SpawnFailed {
        /// Which start it was.
        serial: u64,
        /// Where it would have been.
        place: Place,
        /// Why, in plain words.
        error: String,
    },
    /// The server this app started has ended.
    Exited {
        /// Which start it was.
        serial: u64,
        /// How.
        exit: Exit,
    },
    /// A health check finished.
    Health(Probe),
    /// The wait after a crash is over.
    RestartDue,
    /// Whether the app starts at login, as the system says it now stands.
    AutostartIs(bool),
}

/// What to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Start the server, or find that one answers already (then post [`Event::Attached`]). Post
    /// [`Event::Started`] or [`Event::SpawnFailed`] with this `serial`.
    Spawn {
        /// The number of this start.
        serial: u64,
        /// The server is being brought back after it stopped by itself, which its first log line says.
        after_crash: bool,
    },
    /// Tell the server to stop, with this reason.
    Stop {
        /// The start to stop.
        serial: u64,
        /// What the server's log says.
        reason: StopReason,
    },
    /// Open a web address.
    OpenUrl(String),
    /// Show a folder.
    OpenFolder(PathBuf),
    /// Open a file, such as the log.
    OpenFile(PathBuf),
    /// Turn start at login on or off.
    SetAutostart(bool),
    /// Ask the server the way this says from now on.
    Poll(PollSpec),
    /// Post [`Event::RestartDue`] after this long.
    After(Duration),
    /// Say something on the screen.
    Dialog {
        /// The heading.
        title: String,
        /// The words.
        text: String,
    },
    /// Start the updated app with the same arguments, in place of this one.
    RelaunchTray,
    /// Start this app again for a second server, in this folder and on this port.
    StartAnother {
        /// Its data folder.
        folder: PathBuf,
        /// Its port.
        port: u16,
    },
    /// Draw the menu again.
    Redraw,
    /// Close the app.
    Quit,
}

/// The tray app's state.
#[derive(Debug)]
pub struct Machine {
    place: Place,
    version: String,
    autostart: bool,
    update: Option<String>,
    remote: Option<Remote>,
    last_error: String,
    serial: u64,
    /// The server this app started is running (or being started).
    running: bool,
    /// It answered the last check.
    healthy: bool,
    /// It answered at least once this run, so not answering now means it stopped answering, not that it's starting.
    answered: bool,
    /// A server that something else started is shown.
    outside: bool,
    /// The server should be kept running.
    want_run: bool,
    fails: u32,
    /// A stop asked for is under way.
    stopping: bool,
    restart_after_stop: bool,
    quit_after_stop: bool,
    after_crash: bool,
    /// This app was started by the one before it, after an update.
    took_over: bool,
    polling: PollSpec,
}

impl Machine {
    /// A new machine: nothing running, the app's version, and where things are.
    pub fn new(version: &str, place: Place, autostart: bool) -> Machine {
        let polling = PollSpec { mode: PollMode::Off, url: place.url.clone() };
        Machine {
            place,
            version: version.to_owned(),
            autostart,
            update: None,
            remote: None,
            last_error: String::new(),
            serial: 0,
            running: false,
            healthy: false,
            answered: false,
            outside: false,
            want_run: false,
            fails: 0,
            stopping: false,
            restart_after_stop: false,
            quit_after_stop: false,
            after_crash: false,
            took_over: false,
            polling,
        }
    }

    /// This app was started by the one before it, after an update.
    pub fn takes_over(&mut self) {
        self.took_over = true;
    }

    /// How the server stands.
    pub fn phase(&self) -> Phase {
        match (self.outside, self.running, self.healthy, self.answered) {
            (true, ..) => Phase::Outside { answering: self.healthy },
            (_, true, true, _) => Phase::Running,
            (_, true, false, true) => Phase::NotAnswering,
            (_, true, false, false) => Phase::Starting,
            _ => Phase::Stopped,
        }
    }

    /// What the menu depends on.
    pub fn view(&self) -> View {
        View {
            phase: self.phase(),
            url: self.place.url.clone(),
            last_error: self.last_error.clone(),
            update: self.update.clone(),
            remote: self.remote.clone(),
            autostart: self.autostart,
            version: self.version.clone(),
            data_dir: self.place.data_dir.clone(),
            log_file: self.place.log_file.clone(),
        }
    }

    /// The menu, the icon and the tooltip.
    pub fn model(&self) -> Model {
        menu::build(&self.view())
    }

    /// Where the server is, for the shell.
    pub fn place(&self) -> &Place {
        &self.place
    }

    /// Takes in what happened and says what to do about it.
    pub fn handle(&mut self, event: Event) -> Vec<Effect> {
        let mut out = Vec::new();
        match event {
            Event::Boot { start } => {
                if start {
                    self.want_run = true;
                    self.spawn(&mut out, false);
                }
            }
            Event::Menu(item) => self.menu(item, &mut out),
            Event::Started { serial, place } => {
                if serial == self.serial {
                    self.place = place;
                }
            }
            Event::Attached { place } => {
                self.place = place;
                self.running = false;
                self.outside = true;
                self.want_run = false;
                self.last_error.clear();
            }
            Event::Chose { place, choice } => {
                // Whatever was chosen, the running server is another app's or a terminal's: this one has nothing to
                // show, so it goes.
                self.running = false;
                self.want_run = false;
                match choice {
                    Choice::Open => out.push(Effect::OpenUrl(place.url)),
                    Choice::Another { folder, port } => out.push(Effect::StartAnother { folder, port }),
                    Choice::Exit => {}
                }
                out.push(Effect::Quit);
            }
            Event::SpawnFailed { serial, place, error } => {
                if serial == self.serial {
                    self.place = place;
                    self.running = false;
                    self.want_run = false;
                    self.last_error = error.clone();
                    out.push(Effect::Dialog { title: "WittyMediaServer can't start".into(), text: error });
                }
            }
            Event::Exited { serial, exit } => self.exited(serial, exit, &mut out),
            Event::Health(probe) => self.health(probe),
            Event::RestartDue => {
                if self.want_run && !self.running && !self.outside {
                    self.spawn(&mut out, true);
                }
            }
            Event::AutostartIs(on) => self.autostart = on,
        }
        let spec = self.poll_spec();
        if spec != self.polling {
            self.polling = spec.clone();
            out.push(Effect::Poll(spec));
        }
        out.push(Effect::Redraw);
        out
    }

    fn poll_spec(&self) -> PollSpec {
        let mode = match self.phase() {
            Phase::Stopped => PollMode::Off,
            Phase::Starting => PollMode::Starting,
            Phase::Running | Phase::Outside { answering: true } => PollMode::Healthy,
            Phase::NotAnswering | Phase::Outside { answering: false } => PollMode::Watching,
        };
        PollSpec { mode, url: self.place.url.clone() }
    }

    fn spawn(&mut self, out: &mut Vec<Effect>, after_crash: bool) {
        self.serial += 1;
        self.running = true;
        self.outside = false;
        self.healthy = false;
        self.answered = false;
        self.stopping = false;
        self.last_error.clear();
        out.push(Effect::Spawn { serial: self.serial, after_crash });
    }

    fn stop(&mut self, out: &mut Vec<Effect>, reason: StopReason) {
        self.stopping = true;
        out.push(Effect::Stop { serial: self.serial, reason });
    }

    fn menu(&mut self, item: Item, out: &mut Vec<Effect>) {
        let url = |path: &str| Effect::OpenUrl(format!("{}{path}", self.place.url));
        match item {
            Item::Open => out.push(url("")),
            Item::Remote => out.push(url("/page/admin%2Fconnect")),
            Item::Update => out.push(url("/page/admin%2Fupdate")),
            Item::About => out.push(url("/settings/about")),
            Item::DataFolder => out.push(Effect::OpenFolder(self.place.data_dir.clone())),
            Item::Log => out.push(Effect::OpenFile(self.place.log_file.clone())),
            Item::Autostart => out.push(Effect::SetAutostart(!self.autostart)),
            Item::Toggle if self.outside => {}
            Item::Toggle if self.running => {
                // A choice made in the menu starts the count of quick failures again.
                self.want_run = false;
                self.fails = 0;
                if !self.stopping {
                    self.stop(out, StopReason::TrayStop);
                }
            }
            Item::Toggle => {
                self.want_run = true;
                self.fails = 0;
                self.spawn(out, false);
            }
            Item::Restart if self.outside => {}
            Item::Restart => {
                self.want_run = true;
                self.fails = 0;
                if self.running {
                    self.restart_after_stop = true;
                    if !self.stopping {
                        self.stop(out, StopReason::TrayRestart);
                    }
                } else {
                    self.spawn(out, false);
                }
            }
            Item::Quit => {
                self.want_run = false;
                self.quit_after_stop = true;
                if self.running {
                    if !self.stopping {
                        self.stop(out, StopReason::TrayQuit);
                    }
                } else {
                    out.push(Effect::Quit);
                }
            }
        }
    }

    fn exited(&mut self, serial: u64, exit: Exit, out: &mut Vec<Effect>) {
        if serial != self.serial {
            return;
        }
        // One app hands over to the next once: a server that asks for it again as soon as it starts would go on
        // without end.
        let updated = exit.code == Some(EXIT_RESTART) && !(self.took_over && exit.uptime < QUICK);
        let taken = exit.code == Some(EXIT_RUNNING);
        let asked = std::mem::take(&mut self.stopping);
        self.running = false;
        self.healthy = false;
        if !exit.success && !asked {
            self.last_error = if exit.last_line.is_empty() { "exited".into() } else { exit.last_line.clone() };
        }
        if self.quit_after_stop {
            out.push(Effect::Quit);
            return;
        }
        if asked {
            // This app's own stop: a restart starts again at once, anything else is a stop.
            if std::mem::take(&mut self.restart_after_stop) && self.want_run {
                self.spawn(out, false);
            }
            return;
        }
        if updated {
            self.fails = 0;
        } else if exit.uptime < QUICK {
            self.fails += 1;
        } else {
            self.fails = 0;
        }
        if taken {
            // Another server took the data folder first: show that one, and don't try again.
            self.want_run = false;
            self.outside = true;
            self.last_error.clear();
            return;
        }
        if self.fails >= GIVE_UP_AFTER && !updated {
            self.want_run = false;
            let text = if self.last_error.is_empty() {
                "The server stopped as soon as it started, three times.".to_owned()
            } else {
                format!("The server stopped as soon as it started, three times. It said: {}", self.last_error)
            };
            out.push(Effect::Dialog { title: "WittyMediaServer can't start".into(), text });
            return;
        }
        if self.want_run {
            if updated {
                // The new app starts the new server.
                out.push(Effect::RelaunchTray);
                out.push(Effect::Quit);
            } else {
                // Crashed: back off briefly and bring it back.
                self.after_crash = true;
                out.push(Effect::After(RESTART_AFTER));
            }
        }
    }

    fn health(&mut self, probe: Probe) {
        if !self.running && !self.outside {
            return; // an answer to a question about a server that's gone
        }
        if self.outside
            && !probe.ok
            && let Some(url) = &probe.found_url
        {
            // A background service may have moved to another port.
            self.place.url = url.clone();
        }
        self.healthy = probe.ok;
        if probe.ok {
            self.fails = 0;
            self.answered = self.running;
        }
        self.update = probe.update.filter(|v| valid_version(v));
        if !probe.ok {
            self.remote = None;
        } else if let Some(remote) = probe.remote {
            self.remote = remote;
        }
        if self.outside
            && probe.ok
            && let Some(url) = probe.found_url
        {
            self.place.url = url;
        }
    }

    /// Whether the next start is the app bringing back a server that stopped by itself, and takes that note.
    pub fn take_after_crash(&mut self) -> bool {
        std::mem::take(&mut self.after_crash)
    }
}

/// Whether what the server calls a newer version is one: letters, digits and a few signs, and short. It goes in a
/// menu, so nothing else is let through.
pub fn valid_version(v: &str) -> bool {
    !v.is_empty() && v.len() <= 40 && v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::Row;

    fn place() -> Place {
        Place {
            url: "http://localhost:9797".into(),
            data_dir: "/data".into(),
            log_file: "/data/logs/console.log".into(),
        }
    }

    fn machine() -> Machine {
        Machine::new("0.10.0-alpha", place(), false)
    }

    fn ok() -> Probe {
        Probe { ok: true, ..Probe::default() }
    }

    fn exit(code: i32, secs: u64) -> Exit {
        Exit {
            code: Some(code),
            success: code == 0,
            uptime: Duration::from_secs(secs),
            last_line: "port in use".into(),
        }
    }

    fn has(effects: &[Effect], want: &Effect) -> bool {
        effects.contains(want)
    }

    /// A machine whose server is running and answering.
    fn running() -> Machine {
        let mut m = machine();
        m.handle(Event::Boot { start: true });
        m.handle(Event::Started { serial: 1, place: place() });
        m.handle(Event::Health(ok()));
        assert_eq!(m.phase(), Phase::Running);
        m
    }

    #[test]
    fn opening_the_app_starts_the_server_unless_told_not_to() {
        let mut m = machine();
        let out = m.handle(Event::Boot { start: true });
        assert!(has(&out, &Effect::Spawn { serial: 1, after_crash: false }));
        assert_eq!(m.phase(), Phase::Starting);
        assert!(has(&out, &Effect::Poll(PollSpec { mode: PollMode::Starting, url: place().url })));

        let mut m = machine();
        let out = m.handle(Event::Boot { start: false });
        assert!(!out.iter().any(|e| matches!(e, Effect::Spawn { .. })));
        assert_eq!(m.phase(), Phase::Stopped);
        assert!(out.contains(&Effect::Redraw));
    }

    #[test]
    fn the_status_follows_the_server_from_starting_to_running_to_not_answering() {
        let mut m = machine();
        m.handle(Event::Boot { start: true });
        assert_eq!(m.phase(), Phase::Starting);
        let out = m.handle(Event::Health(ok()));
        assert_eq!(m.phase(), Phase::Running);
        assert!(has(&out, &Effect::Poll(PollSpec { mode: PollMode::Healthy, url: place().url })));
        let out = m.handle(Event::Health(Probe::default()));
        assert_eq!(m.phase(), Phase::NotAnswering, "it answered before, so it isn't starting");
        assert!(out.iter().any(|e| matches!(e, Effect::Poll(PollSpec { mode: PollMode::Watching, .. }))));
        m.handle(Event::Health(ok()));
        assert_eq!(m.phase(), Phase::Running);
    }

    #[test]
    fn stop_from_the_menu_says_why_and_a_second_choice_starts_it_again() {
        let mut m = running();
        let out = m.handle(Event::Menu(Item::Toggle));
        assert!(has(&out, &Effect::Stop { serial: 1, reason: StopReason::TrayStop }));
        let out = m.handle(Event::Exited { serial: 1, exit: exit(0, 600) });
        assert_eq!(m.phase(), Phase::Stopped);
        assert!(!out.iter().any(|e| matches!(e, Effect::After(_) | Effect::Spawn { .. })), "a stop isn't a crash");
        assert!(has(&out, &Effect::Poll(PollSpec { mode: PollMode::Off, url: place().url })));
        let out = m.handle(Event::Menu(Item::Toggle));
        assert!(has(&out, &Effect::Spawn { serial: 2, after_crash: false }));
        assert_eq!(m.phase(), Phase::Starting);
    }

    #[test]
    fn restart_stops_with_its_reason_then_starts_without_a_wait() {
        let mut m = running();
        let out = m.handle(Event::Menu(Item::Restart));
        assert!(has(&out, &Effect::Stop { serial: 1, reason: StopReason::TrayRestart }));
        let out = m.handle(Event::Exited { serial: 1, exit: exit(0, 600) });
        assert!(has(&out, &Effect::Spawn { serial: 2, after_crash: false }));
        assert!(!out.iter().any(|e| matches!(e, Effect::After(_))));
        // The end of the old run is not mistaken for the new one's.
        let out = m.handle(Event::Exited { serial: 1, exit: exit(1, 1) });
        assert_eq!(out, vec![Effect::Redraw]);
        assert_eq!(m.phase(), Phase::Starting);
    }

    #[test]
    fn restart_when_stopped_just_starts() {
        let mut m = machine();
        let out = m.handle(Event::Menu(Item::Restart));
        assert!(has(&out, &Effect::Spawn { serial: 1, after_crash: false }));
    }

    #[test]
    fn quit_stops_the_server_with_its_reason_and_then_closes() {
        let mut m = running();
        let out = m.handle(Event::Menu(Item::Quit));
        assert!(has(&out, &Effect::Stop { serial: 1, reason: StopReason::TrayQuit }));
        assert!(!has(&out, &Effect::Quit), "not before the server has ended");
        let out = m.handle(Event::Exited { serial: 1, exit: exit(0, 900) });
        assert!(has(&out, &Effect::Quit));
    }

    #[test]
    fn quit_with_nothing_running_closes_at_once() {
        let mut m = machine();
        let out = m.handle(Event::Menu(Item::Quit));
        assert!(has(&out, &Effect::Quit));
        assert!(!out.iter().any(|e| matches!(e, Effect::Stop { .. })));
    }

    #[test]
    fn quit_during_a_restart_wins() {
        let mut m = running();
        m.handle(Event::Menu(Item::Restart));
        let out = m.handle(Event::Menu(Item::Quit));
        assert!(!out.iter().any(|e| matches!(e, Effect::Stop { .. })), "already being stopped");
        let out = m.handle(Event::Exited { serial: 1, exit: exit(0, 900) });
        assert!(has(&out, &Effect::Quit));
        assert!(!out.iter().any(|e| matches!(e, Effect::Spawn { .. })));
    }

    #[test]
    fn a_crash_is_started_again_after_a_wait_and_says_so() {
        let mut m = running();
        let out = m.handle(Event::Exited { serial: 1, exit: exit(101, 900) });
        assert_eq!(m.phase(), Phase::Stopped);
        assert!(has(&out, &Effect::After(RESTART_AFTER)));
        let Row::Status(line) = &m.model().rows[0] else { panic!() };
        assert_eq!(line, "○ Stopped — port in use");
        let out = m.handle(Event::RestartDue);
        assert!(has(&out, &Effect::Spawn { serial: 2, after_crash: true }));
        assert!(m.take_after_crash() && !m.take_after_crash());
    }

    #[test]
    fn a_server_that_fails_at_once_three_times_is_given_up_on_with_a_dialog() {
        let mut m = machine();
        m.handle(Event::Boot { start: true });
        for serial in 1..=2u64 {
            let out = m.handle(Event::Exited { serial, exit: exit(1, 1) });
            assert!(has(&out, &Effect::After(RESTART_AFTER)), "failure {serial}");
            let out = m.handle(Event::RestartDue);
            assert!(has(&out, &Effect::Spawn { serial: serial + 1, after_crash: true }));
        }
        let out = m.handle(Event::Exited { serial: 3, exit: exit(1, 1) });
        assert!(!out.iter().any(|e| matches!(e, Effect::After(_))));
        let dialog =
            out.iter().find_map(|e| if let Effect::Dialog { text, .. } = e { Some(text.clone()) } else { None });
        assert!(dialog.is_some_and(|t| t.contains("port in use")));
        // Nothing starts it again by itself, but the menu can.
        assert!(!m.handle(Event::RestartDue).iter().any(|e| matches!(e, Effect::Spawn { .. })));
        let out = m.handle(Event::Menu(Item::Toggle));
        assert!(has(&out, &Effect::Spawn { serial: 4, after_crash: false }));
    }

    #[test]
    fn a_long_run_resets_the_count_of_quick_failures() {
        let mut m = machine();
        m.handle(Event::Boot { start: true });
        m.handle(Event::Exited { serial: 1, exit: exit(1, 1) });
        m.handle(Event::RestartDue);
        m.handle(Event::Exited { serial: 2, exit: exit(1, 1) });
        m.handle(Event::RestartDue);
        m.handle(Event::Exited { serial: 3, exit: exit(1, 3600) });
        m.handle(Event::RestartDue);
        let out = m.handle(Event::Exited { serial: 4, exit: exit(1, 1) });
        assert!(has(&out, &Effect::After(RESTART_AFTER)), "the count started over");
    }

    #[test]
    fn a_failure_to_start_at_all_is_said_in_a_dialog() {
        let mut m = machine();
        m.handle(Event::Boot { start: true });
        let out = m.handle(Event::SpawnFailed {
            serial: 1,
            place: place(),
            error: "No server program was found beside this app.".into(),
        });
        assert!(out.iter().any(|e| matches!(e, Effect::Dialog { text, .. } if text.contains("No server program"))));
        assert_eq!(m.phase(), Phase::Stopped);
        let Row::Status(line) = &m.model().rows[0] else { panic!() };
        assert!(line.contains("No server program"));
    }

    #[test]
    fn a_server_that_was_already_there_is_shown_and_left_alone() {
        let mut m = machine();
        let moved = Place { url: "http://localhost:9800".into(), ..place() };
        m.handle(Event::Boot { start: true });
        m.handle(Event::Attached { place: moved.clone() });
        assert_eq!(m.phase(), Phase::Outside { answering: false });
        m.handle(Event::Health(ok()));
        assert_eq!(m.phase(), Phase::Outside { answering: true });
        let out = m.handle(Event::Menu(Item::Toggle));
        assert_eq!(out, vec![Effect::Redraw], "it isn't this app's to stop");
        assert_eq!(m.handle(Event::Menu(Item::Restart)), vec![Effect::Redraw]);
        let out = m.handle(Event::Menu(Item::Open));
        assert!(has(&out, &Effect::OpenUrl("http://localhost:9800".into())));
        // Quitting leaves it running.
        let out = m.handle(Event::Menu(Item::Quit));
        assert!(has(&out, &Effect::Quit) && !out.iter().any(|e| matches!(e, Effect::Stop { .. })));
    }

    #[test]
    fn a_server_that_exits_because_another_has_the_folder_shows_that_one() {
        let mut m = machine();
        m.handle(Event::Boot { start: true });
        let out = m.handle(Event::Exited { serial: 1, exit: exit(EXIT_RUNNING, 1) });
        assert_eq!(m.phase(), Phase::Outside { answering: false });
        assert!(!out.iter().any(|e| matches!(e, Effect::After(_) | Effect::Dialog { .. })));
    }

    #[test]
    fn an_outside_server_found_on_another_port_is_followed() {
        let mut m = machine();
        m.handle(Event::Attached { place: place() });
        m.handle(Event::Health(Probe {
            ok: true,
            found_url: Some("http://localhost:9900".into()),
            ..Probe::default()
        }));
        assert_eq!(m.place().url, "http://localhost:9900");
        assert_eq!(m.phase(), Phase::Outside { answering: true });
    }

    #[test]
    fn an_update_that_installed_relaunches_the_app() {
        let mut m = running();
        let out = m.handle(Event::Exited {
            serial: 1,
            exit: Exit {
                code: Some(EXIT_RESTART),
                success: false,
                uptime: Duration::from_secs(5),
                last_line: String::new(),
            },
        });
        assert!(has(&out, &Effect::RelaunchTray) && has(&out, &Effect::Quit));
        assert!(!out.iter().any(|e| matches!(e, Effect::Dialog { .. })), "restarting for an update isn't a failure");
    }

    #[test]
    fn the_menu_opens_pages_and_folders_at_the_servers_address() {
        let mut m = running();
        let mut pages = Vec::new();
        for item in [Item::Open, Item::Remote, Item::Update, Item::About] {
            pages.extend(
                m.handle(Event::Menu(item))
                    .into_iter()
                    .filter_map(|e| if let Effect::OpenUrl(u) = e { Some(u) } else { None }),
            );
        }
        assert_eq!(
            pages,
            [
                "http://localhost:9797",
                "http://localhost:9797/page/admin%2Fconnect",
                "http://localhost:9797/page/admin%2Fupdate",
                "http://localhost:9797/settings/about"
            ]
        );
        assert!(has(&m.handle(Event::Menu(Item::DataFolder)), &Effect::OpenFolder("/data".into())));
        assert!(has(&m.handle(Event::Menu(Item::Log)), &Effect::OpenFile("/data/logs/console.log".into())));
    }

    #[test]
    fn start_at_login_asks_for_the_opposite_of_how_it_stands() {
        let mut m = machine();
        assert!(has(&m.handle(Event::Menu(Item::Autostart)), &Effect::SetAutostart(true)));
        m.handle(Event::AutostartIs(true));
        assert!(has(&m.handle(Event::Menu(Item::Autostart)), &Effect::SetAutostart(false)));
        let Some(Row::Action { checked, .. }) = m.model().action(Item::Autostart).cloned() else { panic!() };
        assert_eq!(checked, Some(true));
    }

    #[test]
    fn remote_access_and_updates_come_from_health_checks_and_go_when_it_stops_answering() {
        let mut m = running();
        let remote = Remote { subject: "Anyone with the link".into(), summary: "It is open.".into() };
        m.handle(Event::Health(Probe {
            ok: true,
            update: Some("0.10.1".into()),
            remote: Some(Some(remote.clone())),
            found_url: None,
        }));
        assert_eq!(m.view().remote, Some(remote.clone()));
        assert_eq!(m.view().update.as_deref(), Some("0.10.1"));
        // A check that didn't ask about remote access keeps what is known.
        m.handle(Event::Health(Probe { ok: true, update: Some("0.10.1".into()), ..Probe::default() }));
        assert_eq!(m.view().remote, Some(remote));
        m.handle(Event::Health(Probe::default()));
        assert_eq!(m.view().remote, None);
        assert_eq!(m.view().update, None);
    }

    #[test]
    fn a_version_with_odd_characters_is_never_put_in_the_menu() {
        for bad in ["", "1.0 <b>", "x\ny", &"9".repeat(41)] {
            assert!(!valid_version(bad), "{bad:?}");
        }
        for good in ["0.10.1", "1.0.0-beta.2+7"] {
            assert!(valid_version(good));
        }
        let mut m = running();
        m.handle(Event::Health(Probe { ok: true, update: Some("1; rm".into()), ..Probe::default() }));
        assert_eq!(m.view().update, None);
    }

    #[test]
    fn an_answer_about_a_server_that_has_gone_is_ignored() {
        let mut m = machine();
        let out = m.handle(Event::Health(ok()));
        assert_eq!(m.phase(), Phase::Stopped);
        assert_eq!(out, vec![Effect::Redraw]);
    }

    #[test]
    fn nothing_asks_the_server_while_it_is_stopped() {
        assert_eq!(PollMode::Off.every(), None);
        let fastest =
            [PollMode::Starting, PollMode::Watching, PollMode::Healthy].map(|m| m.every().map(|d| d.as_secs()));
        assert_eq!(fastest, [Some(2), Some(10), Some(30)]);
    }

    #[test]
    fn what_was_chosen_beside_a_running_server_is_done_and_the_app_goes() {
        let chose = |choice| {
            let mut m = Machine::new("0.10.0", place(), false);
            m.handle(Event::Boot { start: true });
            let out =
                m.handle(Event::Chose { place: Place { url: "http://localhost:9800".into(), ..place() }, choice });
            assert!(out.contains(&Effect::Quit), "{out:?}");
            assert!(out.iter().any(|e| matches!(e, Effect::Poll(p) if p.mode == PollMode::Off)));
            out
        };
        assert!(chose(Choice::Open).contains(&Effect::OpenUrl("http://localhost:9800".into())));
        let another = chose(Choice::Another { folder: "/two".into(), port: 9798 });
        assert!(another.contains(&Effect::StartAnother { folder: "/two".into(), port: 9798 }));
        assert!(!chose(Choice::Exit).iter().any(|e| matches!(e, Effect::OpenUrl(_) | Effect::StartAnother { .. })));
    }
}
