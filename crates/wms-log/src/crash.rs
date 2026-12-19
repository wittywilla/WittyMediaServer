// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Crash reports: written when a part of the server panics, and at the next start when the last run ended without
//! stopping cleanly. Kept in a crash folder inside the data folder, at most 2 MB each, and a report that repeats within
//! ten minutes isn't written again.

use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use jiff::{Timestamp, tz::TimeZone};

use crate::{hub::Logger, redact::redact};

/// The biggest a report gets.
pub const MAX_REPORT: usize = 2 << 20;
/// A report with the same signature inside this time isn't written again.
pub const REPEAT_WINDOW: Duration = Duration::from_secs(600);
/// How many reports are kept.
pub const KEPT: usize = 30;
const MARKER: &str = "running";

static RECENT: Mutex<Option<HashMap<u64, Instant>>> = Mutex::new(None);

/// A moment written out in full, like `2026-12-18 10:13:20.5 +00:00:00` (UTC, as short a fraction as it needs).
fn long_text(at: Timestamp) -> String {
    let z = at.to_zoned(TimeZone::UTC);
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

/// Marks a run as started and, on the next start, notices a run that didn't end cleanly.
#[derive(Debug)]
#[must_use = "the run is marked clean when this is dropped"]
pub struct RunMarker {
    file: PathBuf,
}

impl RunMarker {
    /// Marks this run. If the last run left its mark, it didn't stop cleanly (killed, out of memory, power cut): a
    /// report is written from what it left in `log_dir`, and its path returned.
    pub fn start(data_dir: &Path, crash_dir: &Path, log_dir: &Path) -> std::io::Result<(RunMarker, Option<PathBuf>)> {
        let file = data_dir.join(MARKER);
        let mut report = None;
        if let Ok(old) = fs::read_to_string(&file) {
            let mut body = format!(
                "The last run of the server did not stop cleanly: it was killed, ran out of memory, or the power went.\nIt was started: {}\n\nThe last lines of its log:\n",
                old.trim()
            );
            body.push_str(&last_lines(log_dir, 100));
            report = write_report(crash_dir, "unclean stop", "unclean stop", &body)?;
        }
        fs::create_dir_all(data_dir)?;
        fs::write(&file, long_text(Timestamp::now()))?;
        Ok((RunMarker { file }, report))
    }
}

impl Drop for RunMarker {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.file);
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
}
