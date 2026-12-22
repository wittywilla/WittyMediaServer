// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The log files: one a day, written on a thread of their own so a slow disk never holds up a stream. While the folder
//! can't be used, lines wait in memory and the folder is tried again now and then.

use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Serialize;

use crate::limits::{self, Limits};

/// Start a new file after this many bytes, or sooner when little is kept ([`Limits::file_size`]).
pub const MAX_FILE: u64 = 20 << 20;
/// Keep the newest files that fit in this, whatever their age, unless the owner chose.
pub const MAX_TOTAL: u64 = 200 << 20;
/// How many lines wait for the folder, at most.
const WAITING: usize = 4096;
const RETRY: Duration = Duration::from_secs(30);
const FLUSH: Duration = Duration::from_secs(2);
/// With less than this free on the logs' drive, only warnings and errors are written: the room is for the database.
const LOW_DISK: u64 = 100 << 20;
/// How often the room is looked at, while lines come.
const LOOK: Duration = Duration::from_secs(60);
const NEARLY_FULL: &str = "The drive is nearly full, so only warnings and errors are written.";

/// Says how much is free on the drive of a folder; `None` when it can't be told.
pub type FreeBytes = fn(&Path) -> Option<u64>;

/// Whether the log folder can be used.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Health {
    /// The folder.
    pub dir: PathBuf,
    /// Why it can't be used, or `None` when it can.
    pub problem: Option<String>,
    /// Lines never written because the queue was full.
    pub dropped: u64,
    /// Lines waiting in memory for the folder.
    pub waiting: usize,
    /// Lines that couldn't be written and aren't waiting any more.
    pub lost: u64,
    /// Whether the drive is nearly full, so only warnings and errors are written.
    pub low_disk: bool,
    /// Lines left out because the drive is nearly full.
    pub quieted: u64,
    /// How much is kept.
    pub limits: Limits,
}

pub(crate) enum Msg {
    /// A day's line, and whether it goes in even when the drive is nearly full.
    Line(Date, String, bool),
    Flush(SyncSender<()>),
    Dir(PathBuf, SyncSender<Result<(), String>>),
    Limits(Limits),
    Stop,
}

pub(crate) struct Writer {
    pub(crate) tx: SyncSender<Msg>,
    pub(crate) health: Arc<Mutex<Health>>,
    pub(crate) free: Arc<OnceLock<FreeBytes>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

/// Checks that files can be made in `dir`.
pub fn check_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let probe = dir.join(format!(".write-test-{}", std::process::id()));
    File::create(&probe).map_err(|e| format!("{}: {e}", dir.display()))?;
    let _ = fs::remove_file(probe);
    Ok(())
}

/// The log file of a day.
pub fn file_name(day: Date, part: u32) -> String {
    let d = day.to_string();
    if part <= 1 { format!("server-{d}.log") } else { format!("server-{d}.{part}.log") }
}

/// Whether a file name is one of the server's log files.
pub fn is_log_file(name: &str) -> bool {
    limits::day_and_part(name).is_some()
}

struct State {
    dir: PathBuf,
    file: Option<(Date, u32, u64, BufWriter<File>)>,
    waiting: VecDeque<(Date, String)>,
    health: Arc<Mutex<Health>>,
    dirty: bool,
    free: Arc<OnceLock<FreeBytes>>,
    looked: Option<Instant>,
    low: bool,
    /// How much is kept. Until the owner's choice is known nothing is deleted, or a start would clean by the defaults.
    limits: Option<Limits>,
}

impl State {
    fn set_problem(&self, problem: Option<String>) {
        let mut h = self.health.lock().unwrap_or_else(PoisonError::into_inner);
        h.problem = problem.or_else(|| self.low.then(|| NEARLY_FULL.to_owned()));
        h.waiting = self.waiting.len();
    }

    fn move_to(&mut self, dir: PathBuf) -> Result<(), String> {
        check_dir(&dir)?;
        self.flush();
        self.file = None;
        self.dir = dir.clone();
        self.health.lock().unwrap_or_else(PoisonError::into_inner).dir = dir;
        self.retry();
        Ok(())
    }

    fn file_size(&self) -> u64 {
        self.limits.unwrap_or_default().file_size()
    }

    /// Deletes what is beyond the owner's limits.
    fn clean(&self, today: Date) {
        if let Some(limits) = self.limits {
            self.clean_to(today, limits);
        }
    }

    fn clean_to(&self, today: Date, limits: Limits) {
        let growing = self.file.as_ref().map(|(day, part, ..)| file_name(*day, *part));
        limits::clean(&self.dir, today, limits, growing.as_deref());
    }

    fn open(&mut self, day: Date) -> Result<(), String> {
        check_dir(&self.dir)?;
        // On from the newest part: the earlier ones may have been cleaned away.
        let mut part = limits::newest_part(&self.dir, day);
        loop {
            let path = self.dir.join(file_name(day, part));
            let size = fs::metadata(&path).map_or(0, |m| m.len());
            if size >= self.file_size() {
                part += 1;
                continue;
            }
            let f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            self.file = Some((day, part, size, BufWriter::new(f)));
            self.clean(day);
            return Ok(());
        }
    }

    fn write(&mut self, day: Date, line: &str) -> Result<(), String> {
        let need_new = match &self.file {
            Some((d, _, size, _)) => *d != day || *size >= self.file_size(),
            None => true,
        };
        if need_new {
            if let Some((_, _, _, mut w)) = self.file.take() {
                let _ = w.flush();
            }
            self.open(day)?;
        }
        if let Some((_, _, size, w)) = &mut self.file {
            w.write_all(line.as_bytes()).and_then(|()| w.write_all(b"\n")).map_err(|e| e.to_string())?;
            *size += line.len() as u64 + 1;
            self.dirty = true;
        }
        Ok(())
    }

    /// Looks at the room on the drive now and then, and says when that changes what is written.
    fn look(&mut self) {
        let Some(free) = self.free.get() else { return };
        if self.looked.is_some_and(|at| at.elapsed() < LOOK) {
            return;
        }
        self.looked = Some(Instant::now());
        let free = free(&self.dir);
        let low = free.is_some_and(|free| free < LOW_DISK);
        if low != self.low {
            self.low = low;
            self.health.lock().unwrap_or_else(PoisonError::into_inner).low_disk = low;
            if low {
                let (free_mb, dir) = (free.unwrap_or(0) >> 20, self.dir.display());
                tracing::error!(target: "server", free_mb, %dir, "the drive the logs are on is nearly full: only warnings and errors are written");
                let keep_days = self.limits.map_or(limits::MOST_DAYS, |l| l.keep_days);
                self.clean_to(day_of(Timestamp::now()), Limits { max_size: MAX_FILE, keep_days });
            } else {
                tracing::info!(target: "server", "the drive the logs are on has room again");
            }
        }
    }

    fn put(&mut self, day: Date, line: String, important: bool) {
        self.look();
        if self.low && !important {
            self.health.lock().unwrap_or_else(PoisonError::into_inner).quieted += 1;
            return self.set_problem(None);
        }
        if self.waiting.is_empty() {
            match self.write(day, &line) {
                Ok(()) => return self.set_problem(None),
                Err(e) => {
                    self.file = None;
                    self.set_problem(Some(e));
                }
            }
        }
        if self.waiting.len() >= WAITING {
            self.waiting.pop_front();
            self.health.lock().unwrap_or_else(PoisonError::into_inner).lost += 1;
        }
        self.waiting.push_back((day, line));
        self.health.lock().unwrap_or_else(PoisonError::into_inner).waiting = self.waiting.len();
    }

    fn retry(&mut self) {
        while let Some((day, line)) = self.waiting.pop_front() {
            if let Err(e) = self.write(day, &line) {
                self.file = None;
                self.waiting.push_front((day, line));
                return self.set_problem(Some(e));
            }
        }
        self.set_problem(None);
    }

    fn flush(&mut self) {
        if let Some((_, _, _, w)) = &mut self.file {
            let _ = w.flush();
        }
        self.dirty = false;
    }
}

impl Writer {
    pub(crate) fn start(dir: &Path, queue: usize) -> Writer {
        let (tx, rx) = sync_channel(queue);
        let health = Arc::new(Mutex::new(Health { dir: dir.to_path_buf(), ..Health::default() }));
        let free: Arc<OnceLock<FreeBytes>> = Arc::default();
        let mut state = State {
            dir: dir.to_path_buf(),
            file: None,
            waiting: VecDeque::new(),
            health: health.clone(),
            dirty: false,
            free: free.clone(),
            looked: None,
            low: false,
            limits: None,
        };
        if let Err(e) = check_dir(dir) {
            state.set_problem(Some(e));
        }
        let thread = std::thread::Builder::new().name("log-writer".into()).spawn(move || run(&mut state, &rx)).ok();
        Writer { tx, health, free, thread: Mutex::new(thread) }
    }

    pub(crate) fn send(&self, day: Date, line: String, important: bool) {
        if self.tx.try_send(Msg::Line(day, line, important)).is_err() {
            self.health.lock().unwrap_or_else(PoisonError::into_inner).dropped += 1;
        }
    }

    pub(crate) fn flush(&self) {
        let (ack, wait) = sync_channel(1);
        if self.tx.send(Msg::Flush(ack)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(5));
        }
    }

    /// Moves new lines to another folder, which must be usable. Lines waiting for the old folder are tried there.
    pub(crate) fn set_dir(&self, dir: &Path) -> Result<(), String> {
        let (ack, wait) = sync_channel(1);
        self.tx.send(Msg::Dir(dir.to_path_buf(), ack)).map_err(|e| e.to_string())?;
        wait.recv_timeout(Duration::from_secs(5)).map_err(|e| e.to_string())?
    }

    /// Changes how much is kept. What is beyond it goes at once.
    pub(crate) fn set_limits(&self, limits: Limits) {
        self.health.lock().unwrap_or_else(PoisonError::into_inner).limits = limits;
        let _ = self.tx.send(Msg::Limits(limits));
    }

    pub(crate) fn stop(&self) {
        let _ = self.tx.send(Msg::Stop);
        if let Some(t) = self.thread.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let _ = t.join();
        }
    }
}

fn run(state: &mut State, rx: &Receiver<Msg>) {
    loop {
        // Idle: wait for ever. Only a folder that fails, or unwritten data, sets a timer.
        let wait = if !state.waiting.is_empty() {
            Some(RETRY)
        } else if state.dirty {
            Some(FLUSH)
        } else {
            None
        };
        let msg = match wait {
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(d) => rx.recv_timeout(d),
        };
        match msg {
            Ok(Msg::Line(day, line, important)) => state.put(day, line, important),
            Ok(Msg::Dir(dir, ack)) => {
                let _ = ack.send(state.move_to(dir));
            }
            Ok(Msg::Limits(limits)) => {
                state.limits = Some(limits);
                state.clean(day_of(Timestamp::now()));
            }
            Ok(Msg::Flush(ack)) => {
                state.retry();
                state.flush();
                let _ = ack.send(());
            }
            Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => {
                state.retry();
                state.flush();
                return;
            }
            Err(RecvTimeoutError::Timeout) => {
                if state.waiting.is_empty() {
                    state.flush();
                } else {
                    state.retry();
                }
            }
        }
    }
}

/// The UTC day a moment falls on: the day whose file it is written to.
pub fn day_of(at: Timestamp) -> Date {
    at.to_zoned_datetime(TimeZone::UTC).date()
}

/// Today's date in UTC.
#[cfg(test)]
pub(crate) fn today() -> Date {
    day_of(Timestamp::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_utc_day_rolls_to_its_own_file_name() {
        let late = Timestamp::new(1_781_000_000, 0).expect("time"); // 2026-06-09 10:13:20 UTC
        let next = Timestamp::new(1_781_000_000 + 14 * 3600, 0).expect("time"); // 2026-06-10 00:13:20 UTC
        assert_eq!(file_name(day_of(late), 1), "server-2026-06-09.log");
        assert_eq!(file_name(day_of(late), 3), "server-2026-06-09.3.log");
        assert_eq!(file_name(day_of(next), 1), "server-2026-06-10.log");
    }

    #[test]
    fn a_drive_that_is_nearly_full_takes_only_what_matters() {
        let dir = tempfile::tempdir().expect("dir");
        let w = Writer::start(dir.path(), 16);
        let _ = w.free.set(|_| Some(50 << 20));
        w.send(today(), "chatter".into(), false);
        w.send(today(), "an error".into(), true);
        w.flush();
        let text = fs::read_to_string(dir.path().join(file_name(today(), 1))).expect("file");
        assert_eq!(text, "an error\n");
        assert_eq!(w.health.lock().expect("lock").problem.as_deref(), Some(NEARLY_FULL));
        w.stop();
    }

    #[test]
    fn lines_are_written_and_old_files_cleaned() {
        let dir = tempfile::tempdir().expect("dir");
        let w = Writer::start(dir.path(), 16);
        w.send(today(), "one".into(), false);
        w.send(today(), "two".into(), false);
        w.flush();
        let text = fs::read_to_string(dir.path().join(file_name(today(), 1))).expect("file");
        assert_eq!(text, "one\ntwo\n");
        for d in 1..=20 {
            fs::write(dir.path().join(format!("server-2020-01-{d:02}.log")), "x").expect("write");
        }
        w.set_limits(Limits::default());
        w.stop();
        assert_eq!(fs::read_dir(dir.path()).expect("folder").count(), 1, "only today's is left");
    }

    #[test]
    fn a_bad_folder_keeps_lines_until_it_works() {
        let dir = tempfile::tempdir().expect("dir");
        let blocker = dir.path().join("blocked");
        fs::write(&blocker, "a file, not a folder").expect("write");
        let w = Writer::start(&blocker.join("logs"), 16);
        w.send(today(), "kept".into(), false);
        w.flush();
        let h = w.health.lock().expect("health").clone();
        assert!(h.problem.is_some());
        assert_eq!(h.waiting, 1);
        fs::remove_file(&blocker).expect("remove");
        w.flush();
        let h = w.health.lock().expect("health").clone();
        assert!(h.problem.is_none(), "{h:?}");
        w.stop();
        let text = fs::read_to_string(blocker.join("logs").join(file_name(today(), 1))).expect("file");
        assert_eq!(text, "kept\n");
    }
}

#[cfg(test)]
mod dir_tests {
    use super::*;

    #[test]
    fn new_lines_go_to_a_new_folder() {
        let (a, b) = (tempfile::tempdir().expect("a"), tempfile::tempdir().expect("b"));
        let w = Writer::start(a.path(), 16);
        w.send(today(), "one".into(), false);
        w.set_dir(b.path()).expect("moved");
        w.send(today(), "two".into(), false);
        w.flush();
        assert_eq!(fs::read_to_string(a.path().join(file_name(today(), 1))).expect("a"), "one\n");
        assert_eq!(fs::read_to_string(b.path().join(file_name(today(), 1))).expect("b"), "two\n");
        assert_eq!(w.health.lock().expect("health").dir, b.path());
        let blocker = a.path().join("f");
        fs::write(&blocker, "x").expect("write");
        assert!(w.set_dir(&blocker.join("sub")).is_err());
        w.stop();
    }
}
