// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What changed in every version after the running one, from the notes of the releases a check has read already, so
//! nothing more is asked for.

use serde::Serialize;

use crate::{
    release::{GhRelease, Running},
    version::{Channel, compare, read},
};

/// The most notes kept of one version.
const MAX_CHANGE_BYTES: usize = 48 << 10;
/// The most notes kept in all. The newest version's are kept whatever their size.
const MAX_CHANGES_BYTES: usize = 160 << 10;
/// What notes that were cut end with.
const MORE: &str = "\n\n*More is on the release page.*";

/// What one version changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    /// The version, with no `v`.
    pub version: String,
    /// What is new in it, in Markdown.
    pub notes: String,
}

/// What changed in the versions after the running one, up to `newest`, newest first. Versions the channel this copy
/// follows doesn't offer, and releases whose notes don't say what is new, are left out.
pub(crate) fn changes(releases: &[GhRelease], running: &Running<'_>, follows: Channel, newest: &str) -> Vec<Change> {
    let mut found: Vec<Change> = releases
        .iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let version = r.tag_name.strip_prefix('v').unwrap_or(&r.tag_name);
            let wanted = running.is_before(r)
                && compare(version, newest).is_le()
                && read(version).is_some_and(|v| follows.offers(&v));
            let notes = clip(whats_new(r.body.as_deref().filter(|_| wanted)?)?);
            Some(Change { version: version.to_owned(), notes })
        })
        .collect();
    found.sort_by(|a, b| compare(&b.version, &a.version));
    let mut total = 0;
    let fit = found.iter().take_while(|c| {
        let first = total == 0;
        total += c.notes.len();
        first || total <= MAX_CHANGES_BYTES
    });
    let fit = fit.count();
    found.truncate(fit);
    found
}

/// The "What's new" part of a release's notes; the rest is about which file to download.
fn whats_new(body: &str) -> Option<String> {
    let mut lines = Vec::new();
    let (mut inside, mut code) = (false, false);
    for line in body.lines() {
        let start = line.trim_start();
        if start.starts_with("```") || start.starts_with("~~~") {
            code = !code;
        }
        if let Some(title) = line.strip_prefix("## ").filter(|_| !code) {
            if inside {
                break;
            }
            inside = title.trim().to_lowercase().replace('’', "'").starts_with("what's new");
        } else if inside {
            lines.push(line);
        }
    }
    let notes = lines.join("\n").trim().to_owned();
    (!notes.is_empty()).then_some(notes)
}

/// Keeps the notes within their size, cut at the end of a line where there is one, and says that there is more.
fn clip(mut notes: String) -> String {
    if notes.len() <= MAX_CHANGE_BYTES {
        return notes;
    }
    let mut cut = MAX_CHANGE_BYTES;
    while !notes.is_char_boundary(cut) {
        cut -= 1;
    }
    notes.truncate(cut);
    if let Some(line) = notes.rfind('\n').filter(|at| *at > cut / 2) {
        notes.truncate(line);
    }
    notes.truncate(notes.trim_end().len());
    notes + MORE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str, body: &str) -> GhRelease {
        GhRelease { tag_name: format!("v{version}"), body: Some(body.into()), ..GhRelease::default() }
    }

    const NEW: &str = "## What's new in this version\r\n\r\n- **Banner.**\r\n\r\n```\r\n## in code\r\n```\r\n\r\n## Which file to download\r\n\r\n| a | b |\r\n";

    #[test]
    fn every_version_after_the_running_one_says_what_is_new() {
        let list = [
            release("0.9.0-alpha", NEW),
            release("0.9.1-alpha", "Some words.\n\n## Which file to download\n\n| a | b |\n"),
            GhRelease { draft: true, ..release("0.9.2-alpha", NEW) },
            release("0.10.0-alpha", "## What’s new\n\n- Rust.\n"),
            release("0.11.0-alpha", NEW),
            release("0.8.5-alpha", NEW),
            release("nightly", NEW),
        ];
        let after = |list: &[GhRelease], current: &str, follows, newest: &str| {
            changes(list, &Running::new(list, current), follows, newest)
        };
        let got = after(&list, "0.8.5-alpha", Channel::Alpha, "0.10.0-alpha");
        let versions: Vec<&str> = got.iter().map(|c| c.version.as_str()).collect();
        assert_eq!(versions, ["0.10.0-alpha", "0.9.0-alpha"], "newest first, by number and not by letter");
        assert_eq!(got[0].notes, "- Rust.");
        assert_eq!(got[1].notes, "- **Banner.**\n\n```\n## in code\n```");
        // Someone on finished versions isn't told about the early ones between them.
        let list = [release("1.1.0", NEW), release("1.1.0-beta", NEW)];
        let got = after(&list, "1.0.0", Channel::Stable, "1.1.0");
        assert_eq!(got.iter().map(|c| c.version.as_str()).collect::<Vec<_>>(), ["1.1.0"]);
    }

    #[test]
    fn long_notes_are_cut_and_say_so() {
        let long = format!("## What's new\n\n{}", "- wörd\n".repeat(20_000));
        let list: Vec<GhRelease> = (1..=9).map(|n| release(&format!("1.{n}.0"), &long)).collect();
        let got = changes(&list, &Running::new(&list, "1.0.0"), Channel::Stable, "1.9.0");
        assert_eq!(got.len(), 3, "as many as fit");
        for c in &got {
            assert!(c.notes.len() <= MAX_CHANGE_BYTES + MORE.len() && c.notes.ends_with(MORE), "{}", c.version);
            assert!(c.notes.trim_end_matches(MORE).ends_with("- wörd"), "at the end of a line");
        }
        // One line with no end is cut inside a word, but never inside a letter.
        let one = release("1.1.0", &format!("## What's new\n\n{}", "ö".repeat(40_000)));
        let one = [one];
        let got = changes(&one, &Running::new(&one, "1.0.0"), Channel::Stable, "1.1.0");
        assert!(got[0].notes.ends_with(MORE));
    }
}
