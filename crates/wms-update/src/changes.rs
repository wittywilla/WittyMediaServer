// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What changed in every version after the one running, in the words of CHANGELOG.md, or, when that can't be read, of
//! each release's own "What's new". The rest of a release's notes says which file to download, and belongs on its page.

use crate::{
    release::GhRelease,
    version::{compare, valid},
};

/// The most of a changelog that is read.
pub(crate) const MAX_CHANGELOG_BYTES: u64 = 2 << 20;
/// The most kept of one version's notes.
const MAX_ONE: usize = 48 << 10;
/// The most kept of them all.
const MAX_ALL: usize = 160 << 10;
/// The most versions.
const MAX_VERSIONS: usize = 20;

/// What one version changed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Change {
    /// The version, with no `v`.
    pub version: String,
    /// What it changed, in Markdown.
    pub notes: String,
}

/// Markdown cut at its `## ` headings, those inside code left alone. What comes before the first has no title.
fn sections(text: &str) -> Vec<(&str, String)> {
    let mut out = vec![("", String::new())];
    let mut code = false;
    for line in text.lines() {
        let start = line.trim_start();
        if start.starts_with("```") || start.starts_with("~~~") {
            code = !code;
        }
        match line.strip_prefix("## ").filter(|_| !code) {
            Some(title) => out.push((title.trim(), String::new())),
            None => {
                if let Some((_, body)) = out.last_mut() {
                    body.push_str(line);
                    body.push('\n');
                }
            }
        }
    }
    out
}

/// Notes of at most [`MAX_ONE`] bytes, cut at the end of a line where one is near, saying that there's more.
fn clip(notes: &str) -> String {
    let notes = notes.trim();
    if notes.len() <= MAX_ONE {
        return notes.to_owned();
    }
    let end = notes.floor_char_boundary(MAX_ONE);
    let cut = notes[..end].rfind('\n').filter(|at| *at >= MAX_ONE / 2).unwrap_or(end);
    format!("{}\n\n*More is on the release page.*", notes[..cut].trim_end())
}

/// Those after `from` and up to `to`, the newest first, within the limits.
fn kept<'a>(all: impl Iterator<Item = (&'a str, String)>, from: &str, to: &str) -> Vec<Change> {
    let mut out: Vec<Change> = all
        .filter(|(v, _)| valid(v) && compare(v, from).is_gt() && compare(v, to).is_le())
        .map(|(v, notes)| Change { version: v.to_owned(), notes: clip(&notes) })
        .filter(|c| !c.notes.is_empty())
        .collect();
    out.sort_by(|a, b| compare(&b.version, &a.version));
    out.truncate(MAX_VERSIONS);
    let mut total = 0;
    let mut first = true;
    out.retain(|c| {
        total += c.notes.len();
        std::mem::take(&mut first) || total <= MAX_ALL
    });
    out
}

/// From the changelog's `## <version>` sections.
pub(crate) fn from_changelog(text: &str, from: &str, to: &str) -> Vec<Change> {
    kept(sections(text).into_iter().map(|(title, body)| (title.strip_prefix('v').unwrap_or(title), body)), from, to)
}

/// From the releases' own notes. Notes without a "What's new" say nothing here.
pub(crate) fn from_releases(releases: &[GhRelease], from: &str, to: &str) -> Vec<Change> {
    let all = releases.iter().filter(|g| !g.draft).filter_map(|g| {
        let (_, body) = sections(g.body.as_deref()?).into_iter().find(|(title, _)| {
            let title = title.to_lowercase().replace('’', "'");
            title.starts_with("what's new")
        })?;
        Some((g.tag_name.strip_prefix('v').unwrap_or(&g.tag_name), body))
    });
    kept(all, from, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "# Changelog\r\n\r\n## Unreleased\r\n\r\nsoon\r\n\r\n## 0.9.10\r\n\r\n- ten\r\n\r\n```\r\n## 0.9.99\r\n```\r\n\r\n## v0.9.9\r\n- nine\r\n## 0.9.8\r\n\r\n## 0.9.7\r\n- seven\r\n";

    #[test]
    fn only_the_versions_between_are_kept_newest_first() {
        let c = from_changelog(LOG, "0.9.7", "0.9.10");
        let versions: Vec<&str> = c.iter().map(|c| c.version.as_str()).collect();
        // 0.9.8 says nothing, and the heading inside the code is not one.
        assert_eq!(versions, ["0.9.10", "0.9.9"]);
        assert!(c[0].notes.contains("- ten") && c[0].notes.contains("## 0.9.99"));
        assert_eq!(c[1].notes, "- nine");
        assert!(from_changelog(LOG, "0.9.10", "0.9.10").is_empty());
    }

    #[test]
    fn long_notes_are_cut_and_say_so() {
        let long = format!("## 1.0.0\n{}", "é line\n".repeat(20_000));
        let c = from_changelog(&long, "0.9.0", "1.0.0");
        assert!(c[0].notes.len() < MAX_ONE + 100 && c[0].notes.ends_with("*More is on the release page.*"));
        let many: String = (1..=60).map(|n| format!("## 0.1.{n}\n{}\n", "x".repeat(20 << 10))).collect();
        let c = from_changelog(&many, "0.1.0", "0.1.60");
        assert_eq!((c.len(), c[0].version.as_str()), (8, "0.1.60"));
    }
}
