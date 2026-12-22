// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The real helper: the `wittymediaserver-connect` program, started in server mode next to the server.
//!
//! One run is one child process. The secret goes to it as the first line on its standard input, and nowhere else. Every
//! line it writes on its standard output is an event for the service; its standard error goes to the debug log. If the
//! child dies by itself, a supervisor thread starts it again with the same secret after a growing wait (one second,
//! then two, then four, up to a minute), and sends it the last settings again. The thread sleeps while the child
//! runs, so a server with peer to peer off, or one whose helper is healthy, spends nothing on it.

use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command as Process, ExitStatus, Stdio},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use tokio::sync::mpsc::UnboundedSender;
use zeroize::Zeroizing;

use crate::{
    Error,
    control::{self, Command, Event},
    helper::{Helper, Run, parse_line},
};

/// The program's name, without a folder.
#[cfg(windows)]
const PROGRAM: &str = "wittymediaserver-connect.exe";
/// The program's name, without a folder.
#[cfg(not(windows))]
const PROGRAM: &str = "wittymediaserver-connect";

/// How long a child that was asked to quit has before it is killed.
const QUIT_GRACE: Duration = Duration::from_secs(3);
/// How long a child whose output closed has before it is killed.
const GONE_GRACE: Duration = Duration::from_millis(1500);
/// The longest wait before a child is started again.
const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// A child that lived this long was healthy, so the next wait starts again at one second.
const HEALTHY: Duration = Duration::from_secs(60);

/// How long to wait before starting a child again. `last` is the wait before the child that just ended (`None` for the
/// first death) and `lived` is how long that child ran.
pub(crate) fn next_wait(last: Option<Duration>, lived: Duration) -> Duration {
    match last {
        Some(last) if lived < HEALTHY => (last * 2).min(LONGEST_WAIT),
        _ => Duration::from_secs(1),
    }
}

/// Makes the process to start. Called again for each restart.
type Launcher = Arc<dyn Fn() -> Result<Process, Error> + Send + Sync>;

/// A helper that is a program started as a child process.
#[derive(Clone)]
pub struct ProcessHelper {
    launcher: Launcher,
    events: UnboundedSender<Event>,
}

impl std::fmt::Debug for ProcessHelper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcessHelper").finish_non_exhaustive()
    }
}

impl ProcessHelper {
    /// A helper that starts `wittymediaserver-connect server`: the program at `program` when one is given, and
    /// otherwise the one beside the server's own executable. Every event it writes is sent to `events`.
    pub fn new(program: Option<PathBuf>, events: UnboundedSender<Event>) -> ProcessHelper {
        ProcessHelper::with_launcher(
            Arc::new(move || {
                let path = match &program {
                    Some(path) => path.clone(),
                    None => beside_the_server()?,
                };
                if !path.is_file() {
                    return Err(not_installed());
                }
                let mut process = Process::new(path);
                process.arg("server");
                Ok(process)
            }),
            events,
        )
    }

    /// A helper started however `launcher` says, for tests that start something small instead of the program.
    pub(crate) fn with_launcher(launcher: Launcher, events: UnboundedSender<Event>) -> ProcessHelper {
        ProcessHelper { launcher, events }
    }
}

fn not_installed() -> Error {
    Error::Helper("The connection helper isn't installed next to the server program.".into())
}

fn beside_the_server() -> Result<PathBuf, Error> {
    let exe = std::env::current_exe().map_err(|_| not_installed())?;
    exe.parent().map(|folder| folder.join(PROGRAM)).ok_or_else(not_installed)
}

impl Helper for ProcessHelper {
    fn start(&self, secret: &str) -> Result<Box<dyn Run>, Error> {
        let secret = Zeroizing::new(secret.to_owned());
        let first = spawn(&self.launcher, &secret)?;
        let shared = Arc::new(Shared { live: Mutex::new(Live::default()), changed: Condvar::new() });
        let stdout = attach(&shared, first, None)?;
        let supervisor = {
            let (shared, launcher, events) = (Arc::clone(&shared), Arc::clone(&self.launcher), self.events.clone());
            std::thread::Builder::new()
                .name("p2p-helper".into())
                .spawn(move || supervise(&shared, &launcher, &secret, &events, stdout))
        };
        if let Err(error) = supervisor {
            stop(&shared);
            return Err(Error::Helper(format!("The connection helper couldn't be watched: {error}")));
        }
        Ok(Box::new(ProcessRun { shared }))
    }

    fn port_free(&self, port: u16) -> bool {
        std::net::UdpSocket::bind(("0.0.0.0", port)).is_ok() && std::net::TcpListener::bind(("0.0.0.0", port)).is_ok()
    }
}

/// What the run and its supervisor share.
struct Shared {
    live: Mutex<Live>,
    /// Wakes the supervisor out of its wait when the run is stopped.
    changed: Condvar,
}

#[derive(Default)]
struct Live {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    /// The newest settings, sent again to each child that is started after a death.
    settings: Option<Command>,
    stopping: bool,
}

fn lock(shared: &Shared) -> MutexGuard<'_, Live> {
    shared.live.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One run, as the service holds it.
struct ProcessRun {
    shared: Arc<Shared>,
}

impl Run for ProcessRun {
    fn send(&mut self, command: &Command) -> Result<(), Error> {
        let line = control::write_command(command).map_err(|e| Error::Helper(e.to_string()))?;
        let mut live = lock(&self.shared);
        if matches!(command, Command::Settings(_)) {
            live.settings = Some(command.clone());
        }
        // Between a death and the restart there is nobody to tell. The settings are kept and sent to the next child.
        if let Some(stdin) = live.stdin.as_mut()
            && let Err(error) = writeln!(stdin, "{line}").and_then(|()| stdin.flush())
        {
            tracing::debug!(target: "p2p", %error, "the connection helper could not be written to");
        }
        Ok(())
    }

    fn stop(&mut self) {
        stop(&self.shared);
    }
}

impl Drop for ProcessRun {
    fn drop(&mut self) {
        stop(&self.shared);
    }
}

/// Ends the run for good: asks the child to quit, and kills it when it doesn't within a few seconds.
fn stop(shared: &Shared) {
    let child = {
        let mut live = lock(shared);
        live.stopping = true;
        if let Some(stdin) = live.stdin.as_mut()
            && let Ok(line) = control::write_command(&Command::Quit)
        {
            let _ = writeln!(stdin, "{line}").and_then(|()| stdin.flush());
        }
        live.stdin = None;
        live.child.take()
    };
    shared.changed.notify_all();
    if let Some(child) = child {
        end(child, QUIT_GRACE);
    }
}

/// Waits up to `grace` for the child to be gone, then kills it, and never leaves it unreaped.
fn end(mut child: Child, grace: Duration) -> Option<ExitStatus> {
    let until = Instant::now() + grace;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(25)),
            _ => break,
        }
    }
    let _ = child.kill();
    child.wait().ok()
}

/// A child that has just been started.
struct Spawned {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

/// Starts a child, and gives it the secret as the first line of its input.
fn spawn(launcher: &Launcher, secret: &str) -> Result<Spawned, Error> {
    let mut process = launcher()?;
    process.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut process, 0x0800_0000);
    let mut child =
        process.spawn().map_err(|e| Error::Helper(format!("The connection helper couldn't be started: {e}")))?;
    if let Some(stderr) = child.stderr.take() {
        let _ = std::thread::Builder::new().name("p2p-helper-log".into()).spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                tracing::debug!(target: "p2p", "{line}");
            }
        });
    }
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = end(child, Duration::ZERO);
        return Err(Error::Helper("The connection helper couldn't be connected to.".into()));
    };
    if let Err(error) = writeln!(stdin, "{secret}").and_then(|()| stdin.flush()) {
        let _ = end(child, Duration::ZERO);
        return Err(Error::Helper(format!("The connection helper couldn't be told its secret: {error}")));
    }
    Ok(Spawned { child, stdin, stdout })
}

/// Makes a started child the current one, and tells it the settings it should have. Returns its output. When the run
/// was stopped meanwhile, the child is ended and `Err` comes back.
fn attach(shared: &Shared, spawned: Spawned, settings: Option<&Command>) -> Result<ChildStdout, Error> {
    let Spawned { child, mut stdin, stdout } = spawned;
    let mut live = lock(shared);
    if live.stopping {
        drop(live);
        let _ = end(child, Duration::ZERO);
        return Err(Error::Helper("The connection helper was stopped.".into()));
    }
    let settings = settings.or(live.settings.as_ref());
    if let Some(command) = settings
        && let Ok(line) = control::write_command(command)
        && let Err(error) = writeln!(stdin, "{line}").and_then(|()| stdin.flush())
    {
        tracing::debug!(target: "p2p", %error, "the connection helper could not be written to");
    }
    live.child = Some(child);
    live.stdin = Some(stdin);
    Ok(stdout)
}

/// Watches the child: passes on what it writes, and starts it again when it dies by itself.
fn supervise(shared: &Shared, launcher: &Launcher, secret: &str, events: &UnboundedSender<Event>, first: ChildStdout) {
    let mut output = Some(first);
    let mut wait: Option<Duration> = None;
    loop {
        let started = Instant::now();
        if let Some(stdout) = output.take() {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(event) = parse_line(&line) {
                    let _ = events.send(event);
                }
            }
        }
        // The output closed: the child is gone or going. Clear it away so nothing is written to it.
        let gone = {
            let mut live = lock(shared);
            live.stdin = None;
            live.child.take()
        };
        if let Some(child) = gone {
            let status = end(child, GONE_GRACE);
            tracing::warn!(target: "p2p", ?status, "the connection helper ended");
        }
        let delay = next_wait(wait, started.elapsed());
        wait = Some(delay);
        {
            let live = lock(shared);
            let (live, _) = shared
                .changed
                .wait_timeout_while(live, delay, |live| !live.stopping)
                .unwrap_or_else(PoisonError::into_inner);
            if live.stopping {
                return;
            }
        }
        output = match spawn(launcher, secret).and_then(|spawned| attach(shared, spawned, None)) {
            Ok(stdout) => {
                tracing::info!(target: "p2p", "the connection helper was started again");
                Some(stdout)
            }
            Err(error) => {
                if lock(shared).stopping {
                    return;
                }
                tracing::warn!(target: "p2p", %error, "the connection helper couldn't be started again");
                None
            }
        };
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn the_wait_doubles_to_a_minute() {
        let quick = Duration::from_secs(2);
        let mut wait = next_wait(None, quick);
        let mut seen = vec![wait];
        for _ in 0..8 {
            wait = next_wait(Some(wait), quick);
            seen.push(wait);
        }
        let seconds: Vec<u64> = seen.iter().map(Duration::as_secs).collect();
        assert_eq!(seconds, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    }

    #[test]
    fn a_healthy_child_starts_the_wait_again() {
        assert_eq!(next_wait(Some(Duration::from_secs(32)), Duration::from_secs(60)), Duration::from_secs(1));
        assert_eq!(next_wait(Some(Duration::from_secs(32)), Duration::from_secs(59)), Duration::from_secs(60));
    }

    #[test]
    fn a_missing_program_says_so() {
        let (sender, _events) = tokio::sync::mpsc::unbounded_channel();
        let helper = ProcessHelper::new(Some(PathBuf::from("/nowhere/wittymediaserver-connect")), sender);
        assert!(matches!(
            helper.start("s"),
            Err(Error::Helper(words)) if words == "The connection helper isn't installed next to the server program."
        ));
    }

    #[test]
    fn a_port_in_use_is_not_free() {
        let (sender, _events) = tokio::sync::mpsc::unbounded_channel();
        let helper = ProcessHelper::new(None, sender);
        let held = std::net::TcpListener::bind(("0.0.0.0", 0)).expect("binds");
        let port = held.local_addr().expect("has an address").port();
        assert!(!helper.port_free(port));
    }

    /// A helper whose child is a shell script. The launcher counts how many children were started.
    #[cfg(unix)]
    fn scripted(
        script: &'static str,
    ) -> (ProcessHelper, tokio::sync::mpsc::UnboundedReceiver<Event>, Arc<AtomicUsize>) {
        let (sender, events) = tokio::sync::mpsc::unbounded_channel();
        let starts = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&starts);
        let launcher: Launcher = Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            let mut process = Process::new("sh");
            process.arg("-c").arg(script);
            Ok(process)
        });
        (ProcessHelper::with_launcher(launcher, sender), events, starts)
    }

    #[cfg(unix)]
    fn next(events: &mut tokio::sync::mpsc::UnboundedReceiver<Event>) -> Event {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(event) = events.try_recv() {
                return event;
            }
            assert!(Instant::now() < until, "no event came");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(unix)]
    fn addrs(event: Event) -> Vec<String> {
        match event {
            Event::Addrs(a) => a.addrs,
            other => panic!("expected addrs, not {other:?}"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_secret_is_the_first_line_and_events_come_back() {
        let (helper, mut events, starts) = scripted(r#"read s; echo "{\"type\":\"addrs\",\"addrs\":[\"$s\"]}"; cat"#);
        let mut run = helper.start("s3cret").expect("starts");
        assert_eq!(addrs(next(&mut events)), ["s3cret"]);
        // What is sent reaches the child, which here just gives it back (and it isn't an event).
        run.send(&Command::Quit).expect("sends");
        run.stop();
        // Stopping is for good: nothing starts it again.
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(starts.load(Ordering::SeqCst), 1);
        assert!(events.try_recv().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_child_that_dies_is_started_again_with_the_same_secret_and_settings() {
        // It reads the secret and one more line, says how long that line was, and ends.
        let (helper, mut events, starts) =
            scripted(r#"read s; read l; echo "{\"type\":\"addrs\",\"addrs\":[\"$s\",\"${#l}\"]}""#);
        let mut run = helper.start("again").expect("starts");
        let settings = Command::Settings(Box::new(control::HelperSettings {
            key: "k".into(),
            id: "i".into(),
            name: "n".into(),
            port: 1,
            http_port: 2,
            layers: crate::settings::Layers::default(),
            devices_only: true,
            relay_kbps: 0,
            relay_for_others: false,
            share_kbps: 0,
            share_max_height: 0,
            static_relays: Vec::new(),
            own_relays: Vec::new(),
            devices: Vec::new(),
            enrol_ids: Vec::new(),
            joins: Vec::new(),
            limits: control::Limits::STANDARD,
        }));
        run.send(&settings).expect("sends");
        let first = addrs(next(&mut events));
        assert_eq!(first[0], "again");
        assert_ne!(first[1], "0");
        // After a second the supervisor starts it again, and the settings it was last given go to it first.
        assert_eq!(addrs(next(&mut events)), first);
        assert!(starts.load(Ordering::SeqCst) >= 2);
        run.stop();
    }
}
