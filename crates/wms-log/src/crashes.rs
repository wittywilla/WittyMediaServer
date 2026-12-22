// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The crash reports in a crash folder, as the viewer lists, reads, marks and deletes them. A report is a text file
//! (`crash-<date>-<time>-<signature>.txt`); beside it may be a `.seen` mark and the evidence kept with it: what the
//! flight recorder held (`.flight`) and the execution trace (`.trace`).

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{crash, hub::Logger, redact::redact};

/// The parts that can be kept beside a report.
pub const PARTS: [&str; 2] = ["flight", "trace"];

/// One report, as the viewer lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Crash {
    /// Its name: the file's, without the ending. Safe in an address.
    pub id: String,
    /// What sort: `panic`, `unclean stop`, `saved`...
    pub kind: String,
    /// When it was written, as RFC 3339 in UTC.
    pub time: String,
    /// What it says went wrong, in a line.
    pub summary: String,
    /// The version that wrote it, when it says.
    pub version: String,
    /// Its size in bytes.
    pub size: u64,
    /// Whether an administrator has seen it, so the banner stops pointing at it.
    pub seen: bool,
    /// The parts kept beside it.
    pub parts: Vec<String>,
}

/// Whether `id` can only name a report in the folder: no folder parts and no dots.
pub fn valid_id(id: &str) -> bool {
    id.starts_with("crash-") && id.len() < 100 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn report(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.txt"))
}

fn beside(dir: &Path, id: &str, ending: &str) -> PathBuf {
    dir.join(format!("{id}.{ending}"))
}

/// The time a report's name says, as RFC 3339.
fn time_of(id: &str) -> String {
    let mut parts = id.split('-').skip(1);
    let (Some(d), Some(t)) = (parts.next(), parts.next()) else { return String::new() };
    if d.len() != 8 || t.len() != 6 || !d.bytes().chain(t.bytes()).all(|b| b.is_ascii_digit()) {
        return String::new();
    }
    format!("{}-{}-{}T{}:{}:{}Z", &d[..4], &d[4..6], &d[6..], &t[..2], &t[2..4], &t[4..])
}

fn describe(dir: &Path, path: &Path) -> Option<Crash> {
    let id = path.file_stem()?.to_string_lossy().into_owned();
    if !valid_id(&id) {
        return None;
    }
    let text = fs::read_to_string(path).unwrap_or_default();
    let mut lines = text.lines();
    let head = lines.next().unwrap_or_default();
    let version = head.strip_prefix("WittyMediaServer ").and_then(|r| r.split(' ').next()).unwrap_or_default();
    let kind = head.rsplit_once("crash report: ").map_or("", |(_, k)| k);
    let summary = text
        .lines()
        .find_map(|l| l.strip_prefix("Message: "))
        .or_else(|| text.lines().skip(2).find(|l| !l.trim().is_empty()))
        .unwrap_or_default();
    Some(Crash {
        seen: beside(dir, &id, "seen").exists(),
        parts: PARTS.iter().filter(|p| beside(dir, &id, p).exists()).map(|p| (*p).to_string()).collect(),
        size: fs::metadata(path).map_or(0, |m| m.len()),
        time: time_of(&id),
        summary: redact(summary).chars().take(300).collect(),
        version: version.into(),
        kind: kind.into(),
        id,
    })
}

/// The reports in a folder, newest first.
pub fn list(dir: &Path) -> Vec<Crash> {
    crash::list(dir).iter().filter_map(|p| describe(dir, p)).collect()
}

/// One report's text, with secrets removed. `None` when there is no such report.
pub fn read(dir: &Path, id: &str) -> Option<String> {
    if !valid_id(id) {
        return None;
    }
    fs::read_to_string(report(dir, id)).ok().map(|t| redact(&t))
}

/// Marks a report as seen. `false` when there is no such report.
pub fn mark_seen(dir: &Path, id: &str) -> bool {
    valid_id(id) && report(dir, id).exists() && fs::write(beside(dir, id, "seen"), b"").is_ok()
}

/// Deletes a report and what was kept beside it. `false` when there is no such report.
pub fn delete(dir: &Path, id: &str) -> bool {
    valid_id(id) && report(dir, id).exists() && {
        remove(&report(dir, id));
        true
    }
}

/// Removes a report file and everything beside it.
pub(crate) fn remove(path: &Path) {
    let _ = fs::remove_file(path);
    for ending in ["seen", "flight", "trace"] {
        let _ = fs::remove_file(path.with_extension(ending));
    }
}

/// Where a part of a report is, when it was kept.
pub fn part_path(dir: &Path, id: &str, part: &str) -> Option<PathBuf> {
    if !valid_id(id) || !PARTS.contains(&part) {
        return None;
    }
    Some(beside(dir, id, part)).filter(|p| p.is_file())
}

/// Writes a report of what is happening now, with the flight recorder's last minutes and the execution trace beside
/// it, because something just went wrong. The report is marked seen: the one who asked has seen it.
pub fn save_evidence(dir: &Path, logger: &Logger, summary: &str) -> std::io::Result<Crash> {
    let now = jiff::Timestamp::now().as_nanosecond();
    // Each save is its own report, however alike two are.
    let path = write_evidence(dir, logger, "saved", &now.to_string(), summary)?
        .ok_or_else(|| std::io::Error::other("the report was not written"))?;
    let id = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    mark_seen(dir, &id);
    describe(dir, &path).ok_or_else(|| std::io::Error::other("the report can't be read"))
}

/// Writes a report of what is happening now with the same evidence beside it. `None` when one with this kind and
/// signature was written within ten minutes. The first line of `message` is what the list of reports shows.
pub fn write_evidence(
    dir: &Path,
    logger: &Logger,
    kind: &str,
    signature: &str,
    message: &str,
) -> std::io::Result<Option<PathBuf>> {
    let body = format!("Message: {message}\n\n{}", crate::calls::in_flight());
    let Some(path) = crash::write_report(dir, kind, signature, &body)? else { return Ok(None) };
    logger.flush();
    let write = |ending: &str, work: &dyn Fn(&mut fs::File) -> std::io::Result<usize>| {
        let file = path.with_extension(ending);
        let done = fs::File::create(&file).and_then(|mut f| work(&mut f));
        if done.is_err() {
            let _ = fs::remove_file(&file);
        }
    };
    write("flight", &|f| logger.write_flight(f));
    write("trace", &|f| logger.trace().write(f));
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_are_listed_read_marked_and_deleted() {
        let d = tempfile::tempdir().expect("dir");
        let path =
            crash::write_report(d.path(), "panic", "sig-a", "Message: it broke\nplace x").expect("w").expect("p");
        let all = list(d.path());
        assert_eq!(all.len(), 1);
        let c = &all[0];
        assert_eq!((c.kind.as_str(), c.summary.as_str(), c.seen), ("panic", "it broke", false));
        assert!(c.time.ends_with('Z') && c.version.contains('.'), "{c:?}");
        assert!(read(d.path(), &c.id).expect("text").contains("it broke"));
        assert!(mark_seen(d.path(), &c.id) && list(d.path())[0].seen);
        assert!(!mark_seen(d.path(), "crash-nothing") && read(d.path(), "../etc/passwd").is_none());
        assert!(delete(d.path(), &c.id) && !path.exists() && list(d.path()).is_empty());
        assert!(!delete(d.path(), &c.id));
    }

    #[test]
    fn evidence_is_kept_beside_a_saved_report() {
        let d = tempfile::tempdir().expect("dir");
        let logs = tempfile::tempdir().expect("logs");
        let (log, _layer) = crate::build(logs.path(), "info", false).expect("start");
        let logger = log.logger();
        logger.set_flight(true);
        logger.emit(crate::Record::new(crate::Level::Info, "server", "something odd"));
        let a = save_evidence(d.path(), &logger, "Saved by ann.").expect("saved");
        let b = save_evidence(d.path(), &logger, "Saved by ann.").expect("saved again");
        assert_ne!(a.id, b.id);
        assert!(a.seen && a.parts.contains(&"flight".to_string()), "{a:?}");
        let flight = part_path(d.path(), &a.id, "flight").expect("flight");
        assert!(fs::read_to_string(flight).expect("text").contains("something odd"));
        assert!(part_path(d.path(), &a.id, "goroutines").is_none() && part_path(d.path(), "../x", "flight").is_none());
        assert!(delete(d.path(), &a.id));
        assert!(!d.path().join(format!("{}.flight", a.id)).exists());
        assert_eq!(list(d.path()).len(), 1);
    }
}
