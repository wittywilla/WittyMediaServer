// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Levels and the areas ("categories") of the server that each have one.

use std::collections::BTreeMap;

use serde::Serialize;

/// How much of an area is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Everything.
    Debug,
    /// What happened.
    Info,
    /// What may be wrong.
    Warn,
    /// What went wrong.
    Error,
    /// A recovered crash: written whatever the levels say.
    Crash,
    /// Nothing, except audit records and crashes.
    Off,
}

impl Level {
    /// Reads a level's name (`warning` too; empty means info). `None` for anything else.
    pub fn parse(text: &str) -> Option<Level> {
        match text.trim().to_ascii_lowercase().as_str() {
            "debug" | "trace" => Some(Level::Debug),
            "info" | "" => Some(Level::Info),
            "warn" | "warning" => Some(Level::Warn),
            "error" => Some(Level::Error),
            "off" => Some(Level::Off),
            _ => None,
        }
    }

    /// The level's name.
    pub fn name(self) -> &'static str {
        match self {
            Level::Debug => "debug",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
            Level::Crash => "crash",
            Level::Off => "off",
        }
    }

    pub(crate) fn from_tracing(level: &tracing::Level) -> Level {
        match *level {
            tracing::Level::ERROR => Level::Error,
            tracing::Level::WARN => Level::Warn,
            tracing::Level::INFO => Level::Info,
            _ => Level::Debug,
        }
    }
}

/// One area of the server, with its own level.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Category {
    /// The name used in settings and in each record's `cat`.
    pub id: &'static str,
    /// The name shown to a person.
    pub label: &'static str,
    /// What it records.
    pub description: &'static str,
    /// The level it starts at.
    pub default: &'static str,
}

/// The category of a record that doesn't name one.
pub const DEFAULT_CATEGORY: &str = "server";

/// Every category, in the order the settings page shows them.
pub const CATEGORIES: &[Category] = &[
    Category {
        id: "playback",
        label: "Playback",
        default: "warn",
        description: "What is played and how: direct play or transcoding, codecs, resolution, the chosen audio and subtitle tracks. Includes titles of what you watch.",
    },
    Category {
        id: "transcode",
        label: "Transcoding",
        default: "info",
        description: "FFmpeg: what it was asked to do, including file paths, and what it said when it stopped.",
    },
    Category {
        id: "discs",
        label: "Discs",
        default: "warn",
        description: "Every step the DVD and Blu-ray navigators take: menus, buttons pressed, program chains and cells. Useful when a disc misbehaves.",
    },
    Category {
        id: "games",
        label: "Games",
        default: "info",
        description: "Game sessions: the runner, emulator cores, controllers and the stream to the browser. Includes game titles.",
    },
    Category {
        id: "tv",
        label: "Live TV",
        default: "info",
        description: "Tuners, channels, the guide and recordings.",
    },
    Category {
        id: "library",
        label: "Library scans",
        default: "info",
        description: "Scans, metadata lookups and how files were matched. At the most detailed level, each file and folder name.",
    },
    Category {
        id: "modules",
        label: "Modules",
        default: "info",
        description: "Module helpers starting and stopping, checks for module updates and installing them.",
    },
    Category {
        id: "update",
        label: "Server updates",
        default: "info",
        description: "Checks for a new version, downloading and installing it.",
    },
    Category {
        id: "remote",
        label: "Remote access",
        default: "info",
        description: "HTTPS certificates, your router's port mapping, finding the server on the network.",
    },
    Category {
        id: "auth",
        label: "Sign-ins",
        default: "warn",
        description: "Each sign-in and failed sign-in: account name, address and whether it came from home or away. Lock-outs are always recorded.",
    },
    Category {
        id: "clients",
        label: "App errors",
        default: "warn",
        description: "Errors in the web app and the apps on your devices, sent to this server: crashes, failed requests, and player and game stream errors.",
    },
    Category {
        id: "http",
        label: "Web requests",
        default: "warn",
        description: "Each request to the server: address, page, result and time taken. Sign-in tokens are removed. Failed requests are always recorded.",
    },
    Category {
        id: "sdui",
        label: "Pages and themes",
        default: "info",
        description: "Server-driven pages: publishing and rolling back in the page editor, pages a client could not show, themes and layouts, and each profile's own changes.",
    },
    Category {
        id: "modules-store",
        label: "Module store",
        default: "info",
        description: "Installing, updating and removing modules from the store or a file, and every manual override, which is always recorded with who made it.",
    },
    Category {
        id: "emulators",
        label: "Emulators",
        default: "info",
        description: "Emulators: installing and checking them, the sandbox, screen capture and its stream, input and settings written, BIOS and keys present, crashes with the emulator's last words, and macOS permissions.",
    },
    Category {
        id: "p2p",
        label: "Private connections",
        default: "info",
        description: "Private connections between your devices away from home and this server: the node starting and stopping, how it is reached, devices enrolled or revoked, path changes and connection tests. Keys and invites are never written.",
    },
    Category {
        id: "remotectl",
        label: "Remote control and watch parties",
        default: "info",
        description: "Devices taking control of a player, the commands they send, watch-party rooms, how far apart the players drift and waits that timed out.",
    },
    Category {
        id: "profiles",
        label: "Profiles and parental controls",
        default: "warn",
        description: "Switching profiles, what parental controls refused, screen time used and extra time given. Includes profile names.",
    },
    Category {
        id: "extras",
        label: "Karaoke, canvases and intros",
        default: "info",
        description: "Jobs that separate vocals for karaoke, make canvases and find intros: when each starts, finishes or fails, and why.",
    },
    Category {
        id: "storage",
        label: "Storage",
        default: "info",
        description: "Storage checks and problems reading or writing folders.",
    },
    Category {
        id: "server",
        label: "Everything else",
        default: "info",
        description: "Starting and stopping, the database, settings and anything without an area of its own.",
    },
];

/// Turns any name into a known category id (`server` for an unknown one).
pub fn normalize_category(id: &str) -> &'static str {
    CATEGORIES.iter().find(|c| c.id == id).map_or(DEFAULT_CATEGORY, |c| c.id)
}

/// Whether `id` names a category.
pub fn is_category(id: &str) -> bool {
    CATEGORIES.iter().any(|c| c.id == id)
}

/// The starting level of every category.
pub fn default_levels() -> BTreeMap<&'static str, Level> {
    CATEGORIES.iter().map(|c| (c.id, Level::parse(c.default).unwrap_or(Level::Info))).collect()
}

/// Reads the `logLevels` setting: a JSON map of category to level. Unknown categories and levels are skipped and
/// listed in the second part, so a person can be told.
pub fn parse_levels(json: &str) -> (BTreeMap<&'static str, Level>, Vec<String>) {
    let mut out = BTreeMap::new();
    let mut skipped = Vec::new();
    if json.trim().is_empty() {
        return (out, skipped);
    }
    match serde_json::from_str::<BTreeMap<String, String>>(json) {
        Ok(map) => {
            for (k, v) in map {
                match (CATEGORIES.iter().find(|c| c.id == k), Level::parse(&v)) {
                    (Some(c), Some(l)) if v.trim() != "" => {
                        out.insert(c.id, l);
                    }
                    _ => skipped.push(format!("{k}: {v}")),
                }
            }
        }
        Err(_) => skipped.push(json.to_string()),
    }
    (out, skipped)
}

/// Reads the older `logCategories` setting (a comma list of categories switched on at the most detailed level). Only
/// used when `logLevels` isn't set.
pub fn parse_categories(list: &str) -> BTreeMap<&'static str, Level> {
    let mut out = default_levels();
    for id in list.split(',').map(str::trim) {
        if let Some(c) = CATEGORIES.iter().find(|c| c.id == id) {
            out.insert(c.id, Level::Debug);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_parse_and_name() {
        assert_eq!(Level::parse("WARNING"), Some(Level::Warn));
        assert_eq!(Level::parse(""), Some(Level::Info));
        assert_eq!(Level::parse("loud"), None);
        assert_eq!(Level::parse("off").map(Level::name), Some("off"));
        assert!(Level::Off > Level::Crash && Level::Crash > Level::Error);
    }

    #[test]
    fn every_category_has_a_known_default() {
        assert_eq!(CATEGORIES.len(), 21);
        for c in CATEGORIES {
            assert!(Level::parse(c.default).is_some(), "{}", c.id);
        }
        assert_eq!(default_levels()["auth"], Level::Warn);
        assert_eq!(normalize_category("nonsense"), "server");
    }

    #[test]
    fn settings_json_is_read_gently() {
        let (levels, skipped) = parse_levels(r#"{"auth":"debug","nope":"info","http":"loud"}"#);
        assert_eq!(levels["auth"], Level::Debug);
        assert_eq!(skipped.len(), 2);
        assert_eq!(parse_categories("auth, tv")["tv"], Level::Debug);
    }
}
