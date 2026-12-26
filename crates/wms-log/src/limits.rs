// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How much of the log is kept, and the clean-up that sees to it. It deletes files, in a folder the owner may have
//! chosen, so it touches nothing but files with exactly the names the log writer gives its own.

use std::{fs, path::Path};

use jiff::{ToSpan, civil::Date};
use serde::Serialize;

use crate::{
    KEPT,
    writer::{MAX_FILE, MAX_TOTAL, file_name},
};

/// The least that can be kept, in bytes.
pub const LEAST_SIZE: u64 = 20 << 20;
/// The most that can be kept, in bytes.
pub const MOST_SIZE: u64 = 1 << 40;
/// The most days that can be kept.
pub const MOST_DAYS: usize = 3650;

/// How much of the log is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Limits {
    /// The most bytes of log files.
    pub max_size: u64,
    /// The most days, today included.
    pub keep_days: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { max_size: MAX_TOTAL, keep_days: KEPT }
    }
}

impl Limits {
    /// The limits two saved numbers give: a missing one is the default, and one out of range the nearest that isn't.
    pub fn of(max_size: Option<u64>, keep_days: Option<usize>) -> Limits {
        let usual = Limits::default();
        Limits {
            max_size: max_size.unwrap_or(usual.max_size).clamp(LEAST_SIZE, MOST_SIZE),
            keep_days: keep_days.unwrap_or(usual.keep_days).clamp(1, MOST_DAYS),
        }
    }

    /// Limits that keep whatever either of the two would.
    #[must_use]
    pub fn looser(self, other: Limits) -> Limits {
        Limits { max_size: self.max_size.max(other.max_size), keep_days: self.keep_days.max(other.keep_days) }
    }

    /// Start a new file after this many bytes: a few fit in the limit, so that little goes at a time.
    pub fn file_size(&self) -> u64 {
        (self.max_size / 4).min(MAX_FILE)
    }
}

/// The day and part of a log file, from its name; `None` for a name the log writer doesn't give. Later files are
/// greater.
pub fn day_and_part(name: &str) -> Option<(Date, u32)> {
    let middle = name.strip_prefix("server-")?.strip_suffix(".log")?;
    let (day, part) = match middle.split_once('.') {
        Some((day, part)) => (day, part.parse().ok()?),
        None => (middle, 1),
    };
    let day: Date = day.parse().ok()?;
    // Written again it has to be the same, so `server-2026-1-2.log` or a part `01` isn't ours.
    (file_name(day, part) == name).then_some((day, part))
}

/// The newest part of a day's log in `dir`: 1 when there is none yet.
pub(crate) fn newest_part(dir: &Path, day: Date) -> u32 {
    let names = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name());
    let parts = names.filter_map(|n| day_and_part(n.to_str()?)).filter(|(d, _)| *d == day);
    parts.map(|(_, part)| part).max().unwrap_or(1)
}

/// Deletes the log files in `dir` that are too old or beyond the size limit, oldest first, and says how many went.
/// `growing` is the file being written: it stays, and the room it can still take is kept free.
pub fn clean(dir: &Path, today: Date, limits: Limits, growing: Option<&str>) -> usize {
    let days = i64::try_from(limits.keep_days).unwrap_or(i64::MAX).clamp(1, MOST_DAYS as i64);
    let first = today.checked_sub((days - 1).days()).unwrap_or(Date::MIN);
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some((name, at)) = name.to_str().and_then(|n| Some((n, day_and_part(n)?))) else { continue };
        // A link or a folder with such a name was put there by someone.
        if entry.file_type().is_ok_and(|t| t.is_file()) {
            let size = entry.metadata().map_or(0, |m| m.len());
            files.push((at, size, growing == Some(name), entry.path()));
        }
    }
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    let mut total = files.iter().filter(|f| f.2).map(|f| f.1.max(limits.file_size())).sum::<u64>();
    let mut removed = 0;
    for ((day, _), size, growing, path) in files {
        if growing {
            continue;
        }
        total = total.saturating_add(size);
        if (day < first || total > limits.max_size) && fs::remove_file(path).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> Date {
        text.parse().expect("day")
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut all: Vec<_> = fs::read_dir(dir)
            .expect("folder")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        all.sort();
        all
    }

    /// A file of this size that takes no room.
    fn sized(dir: &Path, name: &str, size: u64) {
        fs::File::create(dir.join(name)).expect("file").set_len(size).expect("size");
    }

    #[test]
    fn only_the_writers_own_names_are_log_files() {
        assert_eq!(day_and_part("server-2026-06-09.log"), Some((day("2026-06-09"), 1)));
        assert_eq!(day_and_part("server-2026-06-09.12.log"), Some((day("2026-06-09"), 12)));
        for other in [
            "server-notes.log",
            "server-.log",
            "server-2026-06-09.log.bak",
            "server-2026-06-09-mine.log",
            "server-2026-06-09.1.log",
            "server-2026-06-09.02.log",
            "server-2026-06-09.+2.log",
            "server-2026-06-09.x.log",
            "server-2026-13-09.log",
            "Server-2026-06-09.log",
            "myserver-2026-06-09.log",
            "../server-2026-06-09.log",
        ] {
            assert_eq!(day_and_part(other), None, "{other}");
        }
    }

    #[test]
    fn cleaning_deletes_old_log_files_and_nothing_else() {
        let outer = tempfile::tempdir().expect("dir");
        let dir = outer.path().join("logs");
        fs::create_dir_all(dir.join("server-2001-01-02.log")).expect("a folder with such a name");
        fs::create_dir(dir.join("older")).expect("folder");
        for name in ["server-2001-01-01.log", "server-2001-01-01.2.log", "server-2026-06-09.log"] {
            fs::write(dir.join(name), "x").expect("write");
        }
        let kept = ["holiday.jpg", "server-old.log", "server-2001-01-01.log.gz", "other-2001-01-01.log"];
        for name in kept {
            fs::write(dir.join(name), "mine").expect("write");
        }
        // Beside the folder, and in a folder within it.
        fs::write(outer.path().join("server-2001-01-01.log"), "x").expect("write");
        fs::write(dir.join("older/server-2001-01-01.log"), "x").expect("write");

        assert_eq!(clean(&dir, day("2026-06-10"), Limits::default(), None), 2);
        for name in kept {
            assert_eq!(fs::read_to_string(dir.join(name)).expect("still there"), "mine");
        }
        assert!(dir.join("server-2001-01-02.log").is_dir());
        assert!(dir.join("server-2026-06-09.log").is_file());
        assert!(outer.path().join("server-2001-01-01.log").is_file());
        assert!(dir.join("older/server-2001-01-01.log").is_file());
        assert_eq!(clean(&outer.path().join("missing"), day("2026-06-10"), Limits::default(), None), 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_left_alone_and_so_is_what_it_leads_to() {
        let outer = tempfile::tempdir().expect("dir");
        let dir = outer.path().join("logs");
        fs::create_dir(&dir).expect("folder");
        let film = outer.path().join("mine");
        fs::write(&film, "mine").expect("write");
        std::os::unix::fs::symlink(&film, dir.join("server-2001-01-01.log")).expect("link");
        assert_eq!(clean(&dir, day("2026-06-10"), Limits::default(), None), 0);
        assert_eq!(fs::read_to_string(&film).expect("still there"), "mine");
        assert_eq!(names(&dir), ["server-2001-01-01.log"]);
    }

    #[test]
    fn days_count_from_today() {
        let dir = tempfile::tempdir().expect("dir");
        for d in 1..=10 {
            fs::write(dir.path().join(format!("server-2026-06-{d:02}.log")), "x").expect("write");
        }
        let limits = Limits { keep_days: 3, ..Limits::default() };
        assert_eq!(clean(dir.path(), day("2026-06-10"), limits, None), 7);
        assert_eq!(names(dir.path()), ["server-2026-06-08.log", "server-2026-06-09.log", "server-2026-06-10.log"]);
        // A clock that went back deletes nothing.
        assert_eq!(clean(dir.path(), day("1970-01-01"), limits, None), 0);
    }

    #[test]
    fn beyond_the_size_the_oldest_parts_go_and_the_open_file_stays() {
        let dir = tempfile::tempdir().expect("dir");
        for part in 1..=12 {
            sized(dir.path(), &file_name(day("2026-06-10"), part), 5 << 20);
        }
        let limits = Limits::of(Some(LEAST_SIZE), None);
        assert_eq!(limits.file_size(), 5 << 20);
        clean(dir.path(), day("2026-06-10"), limits, Some("server-2026-06-10.12.log"));
        // Part 10 comes after part 9, whatever the letters say.
        let left = ["server-2026-06-10.10.log", "server-2026-06-10.11.log", "server-2026-06-10.12.log"];
        assert_eq!(names(dir.path()), [&left[..], &["server-2026-06-10.9.log"]].concat());
        assert_eq!(newest_part(dir.path(), day("2026-06-10")), 12);
        assert_eq!(newest_part(dir.path(), day("2026-06-11")), 1);
    }

    #[test]
    fn saved_numbers_out_of_range_are_brought_back_in() {
        assert_eq!(Limits::of(None, None), Limits::default());
        assert_eq!(Limits::of(Some(0), Some(0)), Limits { max_size: LEAST_SIZE, keep_days: 1 });
        assert_eq!(Limits::of(Some(u64::MAX), Some(usize::MAX)), Limits { max_size: MOST_SIZE, keep_days: MOST_DAYS });
    }

    #[test]
    fn nothing_goes_until_the_writer_knows_what_the_owner_keeps() {
        let dir = tempfile::tempdir().expect("dir");
        let old = dir.path().join("server-2001-01-01.log");
        fs::write(&old, "x\n").expect("write");
        let (log, layer) = crate::build(dir.path(), "info", false).expect("start");
        let logger = log.logger();
        tracing::subscriber::with_default(
            tracing_subscriber::layer::SubscriberExt::with(tracing_subscriber::registry(), layer),
            || tracing::info!("the first line opens a file"),
        );
        logger.flush();
        assert!(old.is_file(), "the saved limits aren't read yet");
        logger.set_limits(Limits::default());
        logger.flush();
        assert!(!old.exists());
        assert_eq!(logger.limits(), Limits::default());
    }
}
