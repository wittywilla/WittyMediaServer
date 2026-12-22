// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Crash reports: written when a part of the server panics, and at the next start when the last run ended without
//! stopping cleanly. Kept in a crash folder inside the data folder, at most 2 MB each, and a report that repeats within
//! ten minutes isn't written again.

use std::{
    collections::HashMap,
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use jiff::{Timestamp, tz::TimeZone};
use stdio_override::StderrOverride;

use crate::{hub::Logger, redact::redact};

/// The biggest a report gets.
pub const MAX_REPORT: usize = 2 << 20;
/// A report with the same signature inside this time isn't written again.
pub const REPEAT_WINDOW: Duration = Duration::from_secs(600);
/// How many reports are kept.
pub const KEPT: usize = 30;
const MARKER: &str = "running";
/// Where standard error goes when nothing else keeps it, in the crash folder.
const LAST_WORDS: &str = "stderr.txt";
/// How much of its end goes in a report.
const LAST_WORDS_KEPT: u64 = 64 << 10;

static RECENT: Mutex<Option<HashMap<u64, Instant>>> = Mutex::new(None);

/// A moment written out in full, like `2026-12-18 10:13:20.5 +00:00:00` (UTC, as short a fraction as it needs).
fn long_text(at: Timestamp) -> String {
    let z = at.to_zoned_datetime(TimeZone::UTC);
    let frac = format!("{:09}", z.subsec_nanosecond());
    let frac = frac.trim_end_matches('0');
    format!("{}.{} +00:00:00", z.strftime("%Y-%m-%d %H:%M:%S"), if frac.is_empty() { "0" } else { frac })
}

fn signature(text: &str) -> u64 {
    // FNV-1a: small, and nothing here is secret.
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// Writes a report. Returns its path, or `None` when the same one was written within ten minutes. The text is cut at
/// 2 MB and has secrets removed. `signature_of` is what makes two reports "the same" (a message and a place, not times).
pub fn write_report(dir: &Path, kind: &str, signature_of: &str, body: &str) -> std::io::Result<Option<PathBuf>> {
    let sig = signature(&format!("{kind}\n{signature_of}"));
    {
        let mut recent = RECENT.lock().unwrap_or_else(PoisonError::into_inner);
        let map = recent.get_or_insert_with(HashMap::new);
        map.retain(|_, t| t.elapsed() < REPEAT_WINDOW);
        if map.insert(sig, Instant::now()).is_some() {
            return Ok(None);
        }
    }
    fs::create_dir_all(dir)?;
    let now = Timestamp::now();
    let stamp = now.strftime("%Y%m%d-%H%M%S").to_string();
    let path = dir.join(format!("crash-{stamp}-{:08x}.txt", sig & 0xffff_ffff));
    let mut text = format!(
        "WittyMediaServer {} crash report: {kind}\nTime: {}\n\n{}",
        env!("CARGO_PKG_VERSION"),
        long_text(now),
        redact(body)
    );
    if text.len() > MAX_REPORT {
        let mut cut = MAX_REPORT;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n...[cut at 2 MB]\n");
    }
    fs::File::create(&path)?.write_all(text.as_bytes())?;
    prune(dir);
    Ok(Some(path))
}

/// Whether a file name is a report (and not a part kept beside one).
pub(crate) fn is_report(name: &str) -> bool {
    name.starts_with("crash-") && name.ends_with(".txt")
}

fn prune(dir: &Path) {
    let mut files: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| is_report(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .collect();
    files.sort();
    while files.len() > KEPT {
        crate::crashes::remove(&files.remove(0));
    }
}

/// The reports in a crash folder, newest first.
pub fn list(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| is_report(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .collect();
    files.sort_by(|a, b| b.cmp(a));
    files
}

/// Makes a panic write a crash report (with the flight recorder's last lines and what was being waited for) before
/// the usual message.
pub fn install_panic_hook(dir: PathBuf, logger: Option<Logger>) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        let mut body = format!(
            "A part of the server crashed.\nThread: {thread}\nPlace: {place}\nMessage: {message}\n\n{}\n\n{}",
            std::backtrace::Backtrace::force_capture(),
            crate::calls::in_flight()
        );
        if let Some(l) = &logger {
            let mut tail: Vec<u8> = Vec::new();
            let recs = l.flight_records();
            body.push_str("\nThe last lines the flight recorder kept:\n");
            for r in recs.iter().rev().take(200).rev() {
                let _ = writeln!(tail, "{}", r.to_console());
            }
            body.push_str(&String::from_utf8_lossy(&tail));
            tracing::error!(crash = true, place = %place, "a part of the server crashed: {message}");
            l.flush();
        }
        let _ = write_report(&dir, "panic", &format!("{message}{place}"), &body);
        previous(info);
    }));
}

/// Whether what this program writes to standard error is thrown away: it's closed or the null device, as for a
/// Windows service or a launch agent. A terminal, the desktop app, the system journal and a container's log all keep it.
#[cfg(unix)]
fn errors_are_lost() -> bool {
    use std::os::{fd::AsFd, unix::fs::MetadataExt};
    let Ok(ours) = std::io::stderr().as_fd().try_clone_to_owned() else { return true };
    let (Ok(ours), Ok(null)) = (fs::File::from(ours).metadata(), fs::metadata("/dev/null")) else { return false };
    (ours.dev(), ours.ino()) == (null.dev(), null.ino())
}

#[cfg(windows)]
fn errors_are_lost() -> bool {
    use std::os::windows::io::AsRawHandle;
    std::io::stderr().as_raw_handle().is_null()
}

/// Sends standard error to the crash folder: that is where a program that is stopped outright, by a full stack or a
/// library that gives up, says why. Nothing in the program can catch that.
fn keep_errors(crash_dir: &Path) -> std::io::Result<StderrOverride> {
    fs::create_dir_all(crash_dir)?;
    StderrOverride::from_file(crash_dir.join(LAST_WORDS))
}

/// The end of what the last run wrote to standard error, if it was kept.
fn last_words(crash_dir: &Path) -> Option<String> {
    let mut file = fs::File::open(crash_dir.join(LAST_WORDS)).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(LAST_WORDS_KEPT))).ok()?;
    let mut bytes = Vec::new();
    file.take(LAST_WORDS_KEPT).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// Marks a run as started and, on the next start, notices a run that didn't end cleanly.
#[derive(Debug)]
#[must_use = "the run is marked clean when this is dropped"]
pub struct RunMarker {
    file: PathBuf,
    errors: Option<(StderrOverride, PathBuf)>,
}

impl RunMarker {
    /// Marks this run. If the last run left its mark, it didn't stop cleanly (killed, out of memory, power cut): a
    /// report is written from what it left in `log_dir` and on standard error, and its path returned.
    pub fn start(data_dir: &Path, crash_dir: &Path, log_dir: &Path) -> std::io::Result<(RunMarker, Option<PathBuf>)> {
        RunMarker::begin(data_dir, crash_dir, log_dir, errors_are_lost())
    }

    fn begin(
        data_dir: &Path,
        crash_dir: &Path,
        log_dir: &Path,
        lost: bool,
    ) -> std::io::Result<(RunMarker, Option<PathBuf>)> {
        let file = data_dir.join(MARKER);
        let mut report = None;
        if let Ok(old) = fs::read_to_string(&file) {
            let mut body = format!(
                "The last run of the server did not stop cleanly: it was killed, ran out of memory, or the power went.\nIt was started: {}\n\n",
                old.trim()
            );
            if let Some(words) = last_words(crash_dir) {
                body.push_str(&format!("What it wrote as it ended:\n{words}\n\n"));
            }
            body.push_str("The last lines of its log:\n");
            body.push_str(&last_lines(log_dir, 100));
            report = write_report(crash_dir, "unclean stop", old.trim(), &body)?;
        }
        fs::create_dir_all(data_dir)?;
        fs::write(&file, long_text(Timestamp::now()))?;
        // The last run's are in the report now, or weren't needed.
        let _ = fs::remove_file(crash_dir.join(LAST_WORDS));
        let errors = if lost { keep_errors(crash_dir).ok().map(|to| (to, crash_dir.join(LAST_WORDS))) } else { None };
        Ok((RunMarker { file, errors }, report))
    }

    /// Whether standard error goes to a file in the crash folder. The log must not be printed there as well: it has its
    /// own files.
    pub fn keeps_errors(&self) -> bool {
        self.errors.is_some()
    }
}

impl Drop for RunMarker {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.file);
        if let Some((errors, path)) = self.errors.take() {
            drop(errors);
            let _ = fs::remove_file(path);
        }
    }
}

/// The last `n` lines of the newest log file, as text.
pub fn last_lines(log_dir: &Path, n: usize) -> String {
    let mut names: Vec<_> = fs::read_dir(log_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|f| crate::writer::is_log_file(&f.to_string_lossy())))
        .collect();
    names.sort_by(|a, b| b.cmp(a));
    let Some(newest) = names.first() else { return "(no log file)\n".into() };
    let text = fs::read_to_string(newest).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_written_once_and_bounded() {
        let d = tempfile::tempdir().expect("dir");
        let big = "x".repeat(MAX_REPORT * 2);
        let p = write_report(d.path(), "test", "unique-sig-1", &format!("password=hunter2 {big}"))
            .expect("write")
            .expect("a path");
        let text = fs::read_to_string(&p).expect("read");
        assert!(text.len() <= MAX_REPORT + 100 && text.contains("password=[hidden]"));
        assert!(write_report(d.path(), "test", "unique-sig-1", "again").expect("write").is_none());
        assert!(write_report(d.path(), "test", "unique-sig-2", "other").expect("write").is_some());
        assert_eq!(list(d.path()).len(), 2);
    }

    #[test]
    fn an_unclean_stop_is_noticed_at_the_next_start() {
        let d = tempfile::tempdir().expect("dir");
        let (data, crash, logs) = (d.path().join("data"), d.path().join("crash"), d.path().join("logs"));
        fs::create_dir_all(&logs).expect("logs");
        fs::write(logs.join("server-2026-01-01.log"), "last words\n").expect("log");
        let (first, none) = RunMarker::start(&data, &crash, &logs).expect("start");
        assert!(none.is_none());
        std::mem::forget(first); // a crash: the marker stays
        let (second, report) = RunMarker::start(&data, &crash, &logs).expect("start");
        let text = fs::read_to_string(report.expect("a report")).expect("read");
        assert!(text.contains("did not stop cleanly") && text.contains("last words"));
        drop(second);
        let (_third, none) = RunMarker::start(&data, &crash, &logs).expect("start");
        assert!(none.is_none());
    }

    /// The part of the test below that ends badly, in a process of its own.
    #[test]
    #[ignore = "run by a_run_that_is_stopped_outright_leaves_its_last_words"]
    fn ends_outright() {
        let d = PathBuf::from(std::env::var_os("WMS_LOG_TEST_FOLDER").expect("the folder"));
        let (marker, _) = RunMarker::start(&d.join("data"), &d.join("crash"), &d.join("logs")).expect("start");
        assert!(marker.keeps_errors(), "standard error is the null device here");
        eprintln!("a library gave up, token=abc123secret");
        std::process::abort();
    }

    #[test]
    fn a_run_that_is_stopped_outright_leaves_its_last_words() {
        let d = tempfile::tempdir().expect("dir");
        // Windows gives a program the null device, not nothing, so there the file is asked for below.
        if cfg!(unix) {
            let ended = std::process::Command::new(std::env::current_exe().expect("this test"))
                .args(["--ignored", "--exact", "crash::tests::ends_outright", "--nocapture"])
                .env("WMS_LOG_TEST_FOLDER", d.path())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .expect("run");
            assert!(!ended.success());
        } else {
            fs::create_dir_all(d.path().join("crash")).expect("crash");
            fs::create_dir_all(d.path().join("data")).expect("data");
            fs::write(d.path().join("data").join(MARKER), "then").expect("mark");
            fs::write(d.path().join("crash").join(LAST_WORDS), "a library gave up, token=abc123secret").expect("words");
        }
        let (data, crash, logs) = (d.path().join("data"), d.path().join("crash"), d.path().join("logs"));
        let (marker, report) = RunMarker::begin(&data, &crash, &logs, false).expect("start");
        let text = fs::read_to_string(report.expect("a report")).expect("read");
        assert!(text.contains("What it wrote as it ended:") && text.contains("a library gave up"), "{text}");
        assert!(!text.contains("abc123secret"), "{text}");
        assert!(!marker.keeps_errors() && !crash.join(LAST_WORDS).exists());
    }

    #[test]
    fn a_clean_stop_leaves_no_file_behind() {
        let d = tempfile::tempdir().expect("dir");
        let (data, crash, logs) = (d.path().join("data"), d.path().join("crash"), d.path().join("logs"));
        let (marker, _) = RunMarker::begin(&data, &crash, &logs, true).expect("start");
        assert!(marker.keeps_errors() && crash.join(LAST_WORDS).exists());
        drop(marker);
        assert!(!crash.join(LAST_WORDS).exists());
    }
}
