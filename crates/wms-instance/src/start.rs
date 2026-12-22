// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The work carried out at start, before the server listens.
//!
//! The order the program follows (the rows' numbers are in `docs/plans/parity/system.md`):
//!
//! 1. [`begin`]: the data folder is claimed, so a second server is refused (SYS-038, 039, 044), and a move of the data
//!    folder waiting from last time is applied before anything opens a file there (SYS-186).
//! 2. The program applies a reset, a repair and a restore waiting from last time, makes the folders, sets the time zone
//!    (the backup and settings areas own those steps).
//! 3. [`Started::record`] reads how the last run ended and arms this run's record (SYS-183), then the log is prepared and
//!    [`RunRecorder::log_start`] writes the first line.
//! 4. The server listens, then [`Started::publish`] says where it is (SYS-040).

use std::{
    net::{SocketAddr, TcpListener},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use crate::{
    EXIT_RESTART, EXIT_RUNNING,
    lock::{AcquireError, AcquireOptions, Guard, PublishInfo},
    movedata::{self, MoveResult, MovingNotice, Progress},
    runlog::{RunRecorder, StartedBy},
};

/// What [`begin`] needs to know.
pub struct Options<'a> {
    /// The data folder.
    pub data_dir: PathBuf,
    /// The address the server will answer on, which a move answers on while it copies.
    pub listen: SocketAddr,
    /// Opens that address the way the server does. The server carries on with the same port after a move.
    pub open_port: &'a dyn Fn(SocketAddr) -> std::io::Result<TcpListener>,
    /// This start follows a restart, so a busy folder is waited for.
    pub restarted: bool,
    /// Started by the tray app, which holds the old folder open and starts again after a move.
    pub watch_stdin: bool,
    /// Makes a folder the one that starts use after a move. The configuration owns the pointer.
    pub point_at: &'a dyn Fn(&Path) -> std::io::Result<()>,
    /// How much room the drive of a folder has; `None` skips the check.
    pub free_bytes: &'a dyn Fn(&Path) -> Option<u64>,
    /// Looks for a data folder to use after a move, in the arguments again (a start told to use another).
    pub same_folder: &'a dyn Fn(&Path, &Path) -> bool,
}

/// A data folder claimed, ready for the rest of the start.
#[derive(Debug)]
pub struct Started {
    guard: Guard,
    /// The data folder to use: another one, if a move changed it.
    pub data_dir: PathBuf,
    /// How a move that was waiting went.
    pub moved: Option<MoveResult>,
    /// The server's port, still open from the move.
    port: Mutex<Option<TcpListener>>,
}

/// What to do after [`begin`].
#[derive(Debug)]
pub enum Begin {
    /// Carry on with the start.
    Go(Box<Started>),
    /// Stop with this exit code; what had to be said has been said.
    Exit(i32),
}

/// Claims the data folder and applies a move waiting from last time. Says on standard error what a person needs to know
/// when it can't carry on.
pub fn begin(options: &Options<'_>) -> Begin {
    let acquire = if options.restarted { AcquireOptions::after_restart() } else { AcquireOptions::default() };
    let guard = match claim(&options.data_dir, &acquire) {
        Ok(guard) => guard,
        Err(code) => return Begin::Exit(code),
    };
    let mut started = Started { data_dir: options.data_dir.clone(), guard, moved: None, port: Mutex::default() };
    if movedata::pending(&started.data_dir).is_none() {
        return Begin::Go(Box::new(started));
    }
    let progress = Arc::new(Progress::default());
    let notice: MovingNotice = movedata::show_moving((options.open_port)(options.listen).ok(), progress.clone());
    let applied = movedata::apply(&started.data_dir, &progress, options.point_at, options.free_bytes);
    started.port = Mutex::new(notice.stop());
    started.moved = applied.result.clone();
    let (Some(to), true) = (applied.to, applied.moved) else { return Begin::Go(Box::new(started)) };
    let from = started.data_dir.clone();
    if options.watch_stdin {
        // The tray app holds the old folder's console log open, and shows the old folder in its menu: it starts again, finds
        // the new folder, and starts this server in it.
        eprintln!(
            "the data folder was moved from {} to {} ({} files); starting again there",
            from.display(),
            to.display(),
            applied.result.map(|r| r.files).unwrap_or(0)
        );
        return Begin::Exit(EXIT_RESTART);
    }
    // Let go of the old folder and take the new one.
    drop(started.guard);
    let guard = match claim(&to, &AcquireOptions::default()) {
        Ok(guard) => guard,
        Err(code) => return Begin::Exit(code),
    };
    if !(options.same_folder)(&options.data_dir, &to) {
        tracing::info!(cat = "server", from = %from.display(), to = %to.display(), "the data folder was moved");
    }
    Begin::Go(Box::new(Started { guard, data_dir: to, moved: started.moved, port: started.port }))
}

fn claim(dir: &Path, options: &AcquireOptions) -> Result<Guard, i32> {
    match crate::lock::Instance::acquire(dir, options) {
        Ok(guard) => Ok(guard),
        // Nobody to ask and nothing to attach to: one line, and the code that tells service managers not to restart.
        Err(e @ AcquireError::AlreadyRunning { .. }) | Err(e @ AcquireError::Busy(_)) => {
            eprintln!("{e}");
            Err(EXIT_RUNNING)
        }
        Err(e) => {
            eprintln!("{e}");
            Err(1)
        }
    }
}

impl Started {
    /// The server's port, when a move answered on it: already open, so the server listens on it and opens no other.
    pub fn take_port(&self) -> Option<TcpListener> {
        self.port.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// The lock on the folder.
    pub fn guard(&self) -> &Guard {
        &self.guard
    }

    /// This run's own ID, which the health answer gives out.
    pub fn instance_id(&self) -> &str {
        self.guard.id()
    }

    /// Words to log once the log is up, when the folder couldn't be locked.
    pub fn lock_warning(&self) -> Option<&str> {
        self.guard.warning()
    }

    /// Reads how the last run ended, notes that this one has begun, and returns the record of it.
    pub fn record(&self, version: &str, started_by: StartedBy) -> std::io::Result<RunRecorder> {
        RunRecorder::start(&self.guard, version, started_by)
    }

    /// Says where this server is, once it listens.
    pub fn publish(&self, what: &PublishInfo) -> std::io::Result<()> {
        self.guard.publish(what)
    }

    /// Lets go of the folder, at the very end of a run.
    pub fn release(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options<'a>(dir: &Path, point_at: &'a dyn Fn(&Path) -> std::io::Result<()>) -> Options<'a> {
        Options {
            data_dir: dir.to_owned(),
            listen: "127.0.0.1:0".parse().unwrap(),
            open_port: &|address| TcpListener::bind(address),
            restarted: false,
            watch_stdin: false,
            point_at,
            free_bytes: &|_| None,
            same_folder: &|a, b| a == b,
        }
    }

    #[test]
    fn a_second_start_exits_with_the_running_code() {
        let dir = tempfile::tempdir().unwrap();
        let ok = |_: &Path| Ok(());
        let Begin::Go(first) = begin(&options(dir.path(), &ok)) else { panic!("the first start goes") };
        first.publish(&PublishInfo::default()).unwrap();
        // Same process, so the same as a second program: the lock is the lock's.
        let second = std::thread::spawn({
            let path = dir.path().to_owned();
            move || {
                let ok = |_: &Path| Ok(());
                matches!(begin(&options(&path, &ok)), Begin::Exit(EXIT_RUNNING))
            }
        });
        assert!(second.join().unwrap());
        drop(first);
    }

    #[test]
    fn a_start_after_a_restart_waits_for_the_last_run_to_let_go() {
        let dir = tempfile::tempdir().unwrap();
        let ok = |_: &Path| Ok(());
        let Begin::Go(last) = begin(&options(dir.path(), &ok)) else { panic!("the first start goes") };
        let ends = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(700));
            drop(last);
        });
        let mut o = options(dir.path(), &ok);
        o.restarted = true;
        assert!(matches!(begin(&o), Begin::Go(_)), "it waits, where a plain start would have ended");
        ends.join().unwrap();
    }

    #[test]
    fn a_waiting_move_is_applied_before_the_server_opens_anything() {
        let old = tempfile::tempdir().unwrap();
        std::fs::write(old.path().join("database.sqlite"), "data").unwrap();
        let parent = tempfile::tempdir().unwrap();
        let to = parent.path().join("moved");
        movedata::ask(old.path(), &movedata::Request { to: to.clone(), keep_old: false }).unwrap();
        let pointed = std::cell::Cell::new(false);
        let point = |_: &Path| {
            pointed.set(true);
            Ok(())
        };
        let Begin::Go(started) = begin(&options(old.path(), &point)) else { panic!("goes on in the new folder") };
        assert_eq!(started.data_dir, to);
        assert!(pointed.get());
        assert!(started.moved.as_ref().is_some_and(|m| m.ok));
        assert!(started.take_port().is_some(), "the server goes on with the port the move answered on");
        assert_eq!(std::fs::read_to_string(to.join("database.sqlite")).unwrap(), "data");
        assert!(crate::lock::Instance::held(&to) && !crate::lock::Instance::held(old.path()));
        drop(started);
        // Started by the tray app, which holds the old folder: exit to be started again there.
        let old = tempfile::tempdir().unwrap();
        std::fs::write(old.path().join("x"), "1").unwrap();
        let to = parent.path().join("moved-again");
        movedata::ask(old.path(), &movedata::Request { to: to.clone(), keep_old: false }).unwrap();
        let mut o = options(old.path(), &point);
        o.watch_stdin = true;
        assert!(matches!(begin(&o), Begin::Exit(EXIT_RESTART)));
        assert!(to.join("x").exists());
    }

    #[test]
    fn a_move_that_failed_still_starts_where_it_was() {
        let old = tempfile::tempdir().unwrap();
        movedata::ask(old.path(), &movedata::Request { to: old.path().join("inside"), keep_old: false }).unwrap();
        let ok = |_: &Path| Ok(());
        let Begin::Go(started) = begin(&options(old.path(), &ok)) else { panic!("goes on") };
        assert_eq!(started.data_dir, old.path());
        assert!(started.moved.is_some_and(|m| !m.ok));
    }
}
