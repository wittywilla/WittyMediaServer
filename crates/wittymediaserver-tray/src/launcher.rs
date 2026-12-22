// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Starting the server program, telling it why it's stopped, and noticing when it ends. Nothing here waits in a loop:
//! one thread blocks until the program ends, and two blocks reading what it prints.

use std::{
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use crate::{
    machine::{Event, Exit},
    output::{self, ServerOutput},
    stop::{StopReason, stop_line},
};

/// How long the server is given to stop before it's ended by force.
pub const STOP_WAIT: Duration = Duration::from_secs(8);

/// Where events go.
pub type Post = Arc<dyn Fn(Event) + Send + Sync>;

/// The server program's file name on this system.
pub fn server_name() -> &'static str {
    if cfg!(windows) { "wittymediaserver.exe" } else { "wittymediaserver" }
}

/// Finds the server program: where a package puts it relative to this app (beside it, in `bin/`, or in a macOS
/// app's `Contents/Helpers`; see `wms_update::layout`), then wherever the system looks for programs.
pub fn find_server(tray_exe: Option<&Path>, path_var: Option<OsString>) -> PathBuf {
    let name = server_name();
    let here = tray_exe.and_then(Path::parent);
    if let Some(dir) = here {
        let mut places = vec![dir.to_owned(), dir.join("bin")];
        // `<app>.app/Contents/MacOS/<tray>`.
        if dir.ends_with("Contents/MacOS")
            && let Some(contents) = dir.parent()
        {
            places.push(contents.join("Helpers"));
        }
        if let Some(found) = places.into_iter().map(|p| p.join(name)).find(|p| p.is_file()) {
            return found;
        }
    }
    if let Some(path) = path_var {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    here.map_or_else(|| PathBuf::from(name), |d| d.join(name))
}

/// A server this app started.
pub struct Running {
    /// Its process number.
    pub pid: u32,
    stdin: Mutex<Option<ChildStdin>>,
    gone: Arc<(Mutex<bool>, Condvar)>,
}

impl Running {
    /// Says why, closes the server's input (which is how it knows to stop) and waits for it to end. Past
    /// [`STOP_WAIT`] it is ended by force.
    pub fn stop(&self, reason: StopReason) {
        if let Ok(mut stdin) = self.stdin.lock()
            && let Some(mut input) = stdin.take()
        {
            let _ = input.write_all(stop_line(reason).as_bytes());
            let _ = input.flush();
        }
        let (flag, signal) = &*self.gone;
        let Ok(guard) = flag.lock() else { return };
        let ended = signal.wait_timeout_while(guard, STOP_WAIT, |gone| !*gone).map(|(g, _)| *g).unwrap_or(false);
        if !ended {
            kill(self.pid);
        }
    }

    /// Whether it has ended.
    pub fn ended(&self) -> bool {
        self.gone.0.lock().map(|g| *g).unwrap_or(true)
    }
}

/// Ends a process that didn't stop when asked.
fn kill(pid: u32) {
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("taskkill");
        c.args(["/F", "/PID", &pid.to_string()]);
        c
    } else {
        let mut c = Command::new("kill");
        c.args(["-9", &pid.to_string()]);
        c
    };
    crate::desktop::hide_window(&mut cmd);
    let _ = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// What to start.
pub struct Start {
    /// The server program.
    pub exe: PathBuf,
    /// What it's given, ahead of nothing else: the flags the app was given.
    pub args: Vec<OsString>,
    /// Said in the server's environment: it's being brought back after it stopped by itself.
    pub after_crash: bool,
    /// Which start this is, for the events.
    pub serial: u64,
}

/// Starts the server with its output in `log`. When it ends, `post` gets [`Event::Exited`].
pub fn spawn(start: Start, log: Arc<ServerOutput>, post: Post) -> io::Result<Arc<Running>> {
    let mut cmd = Command::new(&start.exe);
    cmd.args(&start.args)
        .env("WITTY_WATCH_STDIN", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = start.exe.parent().filter(|d| d.is_dir()) {
        cmd.current_dir(dir);
    }
    if start.after_crash {
        cmd.env("WITTY_TRAY_RESTART", "1");
    }
    crate::desktop::hide_window(&mut cmd);
    log.write(format!("\n--- tray: starting {} ---\n", start.exe.display()).as_bytes());
    let mut child: Child = cmd.spawn().inspect_err(|e| log.write(format!("tray: start failed: {e}\n").as_bytes()))?;
    let pid = child.id();
    let stdin = child.stdin.take();
    let (drained, drained_rx) = std::sync::mpsc::channel::<()>();
    let mut pumps = 0;
    for pipe in [child.stdout.take().map(Pipe::Out), child.stderr.take().map(Pipe::Err)].into_iter().flatten() {
        let (log, drained) = (log.clone(), drained.clone());
        pumps += 1;
        std::thread::spawn(move || {
            match pipe {
                Pipe::Out(p) => log.copy_from(p),
                Pipe::Err(p) => log.copy_from(p),
            }
            let _ = drained.send(());
        });
    }
    let gone = Arc::new((Mutex::new(false), Condvar::new()));
    let running = Arc::new(Running { pid, stdin: Mutex::new(stdin), gone: gone.clone() });
    let began = Instant::now();
    let serial = start.serial;
    std::thread::spawn(move || {
        let status = child.wait();
        // What it said last is in the log before it's read; something it left behind holding its output mustn't
        // hold this up for long.
        for _ in 0..pumps {
            let _ = drained_rx.recv_timeout(Duration::from_secs(2));
        }
        let (code, success) = status.as_ref().map(|s| (s.code(), s.success())).unwrap_or((None, false));
        if !success && code != Some(crate::machine::EXIT_RESTART) {
            log.write(format!("--- tray: the server stopped: {} ---\n", describe(code)).as_bytes());
        }
        *gone.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
        gone.1.notify_all();
        let last_line = if success { String::new() } else { output::last_line(log.path()) };
        post(Event::Exited { serial, exit: Exit { code, success, uptime: began.elapsed(), last_line } });
    });
    Ok(running)
}

enum Pipe {
    Out(std::process::ChildStdout),
    Err(std::process::ChildStderr),
}

/// Words for how a server ended.
pub fn describe(code: Option<i32>) -> String {
    match code {
        Some(c) => format!("it exited with code {c}"),
        None => "it was ended by the system".to_owned(),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn script(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("wittymediaserver");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn start(exe: PathBuf) -> (Arc<Running>, mpsc::Receiver<Event>, Arc<ServerOutput>) {
        let dir = exe.parent().unwrap().to_owned();
        let log = Arc::new(ServerOutput::open(&dir.join("console.log"), 1 << 20).unwrap());
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let post: Post = Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        });
        let running = spawn(Start { exe, args: vec![], after_crash: true, serial: 7 }, log.clone(), post).unwrap();
        (running, rx, log)
    }

    #[test]
    fn the_server_is_found_where_each_package_puts_it() {
        // Where the app is, and where its server is, from the package's folder.
        for (app, server) in [
            ("WittyMediaServer", "wittymediaserver"),
            ("WittyMediaServer", "bin/wittymediaserver"),
            (
                "WittyMediaServer.app/Contents/MacOS/WittyMediaServer",
                "WittyMediaServer.app/Contents/Helpers/wittymediaserver",
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let tray = dir.path().join(app);
            let server = dir.path().join(server).with_file_name(server_name());
            for file in [&tray, &server] {
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            }
            std::fs::write(&server, "").unwrap();
            // Another one on the path doesn't win over the package's own.
            let other = dir.path().join("elsewhere");
            std::fs::create_dir(&other).unwrap();
            std::fs::write(other.join(server_name()), "").unwrap();
            assert_eq!(find_server(Some(&tray), Some(other.into_os_string())), server, "{app}");
        }
    }

    #[test]
    fn helpers_is_looked_in_only_from_an_app() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Helpers")).unwrap();
        std::fs::write(dir.path().join("Helpers").join(server_name()), "").unwrap();
        let tray = dir.path().join("tools/WittyMediaServer");
        assert_eq!(find_server(Some(&tray), None), dir.path().join("tools").join(server_name()));
    }

    #[test]
    fn the_server_is_told_why_and_its_end_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        // Writes what it reads to a file, and ends when its input does, as the server does.
        let said = dir.path().join("said");
        let exe = script(
            dir.path(),
            &format!("echo \"hello tc=$WITTY_TRAY_RESTART w=$WITTY_WATCH_STDIN\"\ncat > '{}'\nexit 0", said.display()),
        );
        let (running, rx, log) = start(exe);
        running.stop(StopReason::TrayRestart);
        let Event::Exited { serial, exit } = rx.recv_timeout(Duration::from_secs(10)).unwrap() else { panic!() };
        assert_eq!((serial, exit.success, exit.code), (7, true, Some(0)));
        assert_eq!(std::fs::read_to_string(&said).unwrap(), "stop tray-restart\n");
        assert!(running.ended());
        std::thread::sleep(Duration::from_millis(200));
        let text = std::fs::read_to_string(log.path()).unwrap();
        assert!(text.contains("--- tray: starting"), "{text}");
        assert!(text.contains("hello tc=1 w=1"), "{text}");
    }

    #[test]
    fn a_server_that_fails_reports_its_last_words() {
        let dir = tempfile::tempdir().unwrap();
        let exe = script(dir.path(), "echo 'The server cannot answer on port 80' >&2\nexit 1");
        let (_running, rx, log) = start(exe);
        let Event::Exited { exit, .. } = rx.recv_timeout(Duration::from_secs(10)).unwrap() else { panic!() };
        assert_eq!((exit.success, exit.code), (false, Some(1)));
        assert_eq!(exit.last_line, "The server cannot answer on port 80");
        assert!(std::fs::read_to_string(log.path()).unwrap().contains("it exited with code 1"));
    }

    #[test]
    fn the_server_program_is_found_beside_the_app_then_on_the_path() {
        let beside = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let tray = beside.path().join("wittymediaserver-tray");
        let on_path = script(elsewhere.path(), "exit 0");
        assert_eq!(find_server(Some(&tray), Some(elsewhere.path().into())), on_path);
        let near = script(beside.path(), "exit 0");
        assert_eq!(find_server(Some(&tray), Some(elsewhere.path().into())), near);
        std::fs::remove_file(&near).unwrap();
        std::fs::remove_file(&on_path).unwrap();
        assert_eq!(find_server(Some(&tray), None), near, "not found: where it should be");
    }
}
