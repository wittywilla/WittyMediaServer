// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The log settings: `logLevel`, `logLevels`, `logCategories`, `logDir`, `logFlight` and `logTrace`, read from what
//! was saved and applied to a running logger.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use crate::{
    hub::Logger,
    level::{DEFAULT_CATEGORY, Level, parse_categories, parse_levels},
};

/// What the log settings say. Empty text means "not set".
#[derive(Debug, Clone, Default)]
pub struct Settings {
    /// `logLevel`: debug, info, warn, error or off, for the general area.
    pub level: String,
    /// `logLevels`: a JSON map of area to level.
    pub levels: String,
    /// `logCategories`: the older comma list of areas switched on at the most detailed level. Only read when
    /// `logLevels` isn't set.
    pub categories: String,
    /// `logDir`: the folder for log files; empty = the default.
    pub dir: String,
    /// `logFlight`: `1` or `0`; default on.
    pub flight: Option<bool>,
    /// `logTrace`: `1` or `0`; default on only for a roomy machine.
    pub trace: Option<bool>,
    /// `logMaxSize`: the most bytes of log files; default 200 MB.
    pub max_size: Option<u64>,
    /// `logKeepDays`: the most days of log files; default 14.
    pub keep_days: Option<usize>,
}

/// What applying settings found wrong, in words for a person. The rest still applies.
pub type Warnings = Vec<String>;

/// The default of `logTrace`: on for a roomy machine, off otherwise.
pub fn trace_default(roomy: bool) -> bool {
    roomy
}

/// Reads a `1`/`0` setting.
pub fn parse_flag(text: &str) -> Option<bool> {
    match text.trim() {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    }
}

impl Settings {
    /// The levels these settings give, by area, starting from each area's own default.
    pub fn effective_levels(&self) -> (BTreeMap<&'static str, Level>, Warnings) {
        let mut warnings = Vec::new();
        let mut by = crate::level::default_levels();
        if !self.levels.trim().is_empty() {
            let (set, skipped) = parse_levels(&self.levels);
            by.extend(set);
            warnings.extend(skipped.into_iter().map(|s| format!("The log level `{s}` isn't one this server knows.")));
        } else if !self.categories.trim().is_empty() {
            by = parse_categories(&self.categories);
        }
        match Level::parse(&self.level) {
            Some(l) if !self.level.trim().is_empty() => {
                by.insert(DEFAULT_CATEGORY, l);
            }
            None => warnings.push(format!("`{}` isn't a log level. Use debug, info, warn, error or off.", self.level)),
            _ => {}
        }
        (by, warnings)
    }

    /// How much of the log is kept.
    pub fn limits(&self) -> crate::Limits {
        crate::Limits::of(self.max_size, self.keep_days)
    }

    /// Applies everything to a running logger, live. `roomy` is the machine class, for the `logTrace` default.
    pub fn apply(&self, logger: &Logger, roomy: bool) -> Warnings {
        let (by, warnings) = self.effective_levels();
        logger.reset_levels(&by);
        logger.set_limits(self.limits());
        logger.set_flight(self.flight.unwrap_or(true));
        logger.trace().set_on(self.trace.unwrap_or_else(|| trace_default(roomy)));
        warnings
    }
}

/// The folder log files go in: `setting` when it can be used, otherwise `default`, with a warning saying why.
pub fn resolve_dir(setting: &str, default: &Path) -> (PathBuf, Option<String>) {
    if setting.trim().is_empty() {
        return (default.to_path_buf(), None);
    }
    let want = PathBuf::from(setting.trim());
    match crate::writer::check_dir(&want) {
        Ok(()) => (want, None),
        Err(e) => (
            default.to_path_buf(),
            Some(format!("The log folder can't be used ({e}), so the default folder is used instead.")),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_come_from_the_newest_setting() {
        let s = Settings { levels: r#"{"tv":"debug"}"#.into(), level: "warn".into(), ..Settings::default() };
        let (by, w) = s.effective_levels();
        assert!(w.is_empty());
        assert_eq!((by["tv"], by["server"], by["auth"]), (Level::Debug, Level::Warn, Level::Warn));
        let old = Settings { categories: "tv".into(), ..Settings::default() };
        assert_eq!(old.effective_levels().0["tv"], Level::Debug);
        let both = Settings { levels: "{}".into(), categories: "tv".into(), ..Settings::default() };
        assert_eq!(both.effective_levels().0["tv"], Level::Info);
        assert!(!Settings { level: "loud".into(), ..Settings::default() }.effective_levels().1.is_empty());
    }

    #[test]
    fn a_bad_folder_falls_back_with_a_warning() {
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join("f");
        std::fs::write(&file, "x").expect("write");
        let (got, warn) = resolve_dir(&file.join("logs").to_string_lossy(), dir.path());
        assert_eq!(got, dir.path());
        assert!(warn.is_some());
        let good = dir.path().join("mine");
        assert_eq!(resolve_dir(&good.to_string_lossy(), dir.path()), (good, None));
        assert_eq!(parse_flag("1"), Some(true));
    }

    #[test]
    fn settings_apply_live() {
        let dir = tempfile::tempdir().expect("dir");
        let (log, _layer) = crate::build(dir.path(), "info", false).expect("start");
        let l = log.logger();
        let s = Settings {
            levels: r#"{"auth":"off"}"#.into(),
            flight: Some(false),
            trace: Some(true),
            ..Settings::default()
        };
        s.apply(&l, false);
        assert_eq!(l.levels()["auth"], "off");
        assert!(!l.flight_on() && l.trace().on());
    }
}
