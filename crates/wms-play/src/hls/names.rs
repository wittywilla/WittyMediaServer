// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Session folder names and the start-up clean-up (LIB2-031).
//!
//! The transcode folder is the owner's choice and could hold anything, so only folders named like the ones made here are
//! ever removed: `v-…`, `dvd-…`, `bd-…` and `clip-…` (a session's id and `-r<n>`), and `live-<channel>-r<n>`, a live
//! channel's, which belongs to a module but lives in the same folder and is left behind the same way by a crash.

use std::path::Path;

fn name_chars(s: &str, extra_underscore: bool) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || (extra_underscore && c == '_'))
}

/// Whether a folder's name is one a stream makes: `(v|dvd|bd|clip)-[0-9a-zA-Z-]+` or `live-[0-9a-zA-Z_-]+-r[0-9]+`.
pub fn is_session_dir(name: &str) -> bool {
    for p in ["v-", "dvd-", "bd-", "clip-"] {
        if let Some(rest) = name.strip_prefix(p) {
            return name_chars(rest, false);
        }
    }
    let Some(rest) = name.strip_prefix("live-") else { return false };
    let Some(i) = rest.rfind("-r") else { return false };
    let digits = &rest[i + 2..];
    name_chars(&rest[..i], true) && !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

/// The folder a session gets: its id and a number, so a stopped stream with the same id that is still clearing its folder
/// never shares it with its successor.
pub fn session_dir_name(id: &str, seq: u64) -> String {
    format!("{id}-r{seq}")
}

/// Whether an id may name a session: the folder made from it must be one the clean-up recognises.
pub fn valid_id(id: &str) -> bool {
    is_session_dir(id) && !id.starts_with("live-") && is_session_dir(&session_dir_name(id, 1))
}

/// Removes what an earlier run left in the transcode folder: only folders of the kind a stream makes. Nothing else is
/// touched, not a folder of another name, not a file.
pub fn clean_root(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for e in entries.flatten() {
        let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
        if is_dir && e.file_name().to_str().is_some_and(is_session_dir) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Port of TestCleanRootOnlyTakesItsOwnFolders.
    #[test]
    fn clean_root_only_takes_its_own_folders() {
        let root = tempfile::tempdir().unwrap();
        let mine =
            ["v-0123abcd-a0-s-1-h0-c2-aac-abc123", "dvd-0123-m-VMGM-0-1-1-a0", "bd-0123-p00001-a0-g1", "clip-3-1"];
        let theirs = ["Movies", "video-project"];
        for d in mine.iter().chain(&theirs) {
            std::fs::create_dir_all(root.path().join(d)).unwrap();
        }
        std::fs::write(root.path().join("v-notes.txt"), "x").unwrap();
        // A file named like a session's folder is not a folder.
        std::fs::write(root.path().join("v-a-r1"), "x").unwrap();
        clean_root(root.path());
        for d in mine {
            assert!(!root.path().join(d).exists(), "{d} was left behind");
        }
        for d in theirs {
            assert!(root.path().join(d).exists(), "{d} was deleted");
        }
        assert!(
            root.path().join("v-notes.txt").exists() && root.path().join("v-a-r1").exists(),
            "a file of someone else's was deleted"
        );
    }

    /// Port of TestLiveFoldersLeftBehindAreCleared: a live channel's folder is a leftover; one that only begins the same way
    /// is the owner's.
    #[test]
    fn live_folders_are_told_by_their_ending() {
        for d in ["live-tun-3-r7", "live-lib_12-r1", "live-shift-4_abc-r22"] {
            assert!(is_session_dir(d), "{d}");
        }
        for d in [
            "live-recordings",
            "live-tun-3",
            "live",
            "live-concert-r2x",
            "live--r1",
            "live-x-r",
            "Live-x-r1",
            "v-",
            "v-a b",
            "v-a_b",
            "vid-1",
        ] {
            assert!(!is_session_dir(d), "{d}");
        }
    }

    /// Port of TestSessionIDsMatchCleanup.
    #[test]
    fn session_ids_match_the_clean_up() {
        for id in ["v-0123abcdef-a0-s-1-h0-c2-aac-abc123", "dvd-abc-t1", "bd-1-p00001", "clip-3-1", "v-film-n1080"] {
            assert!(is_session_dir(&session_dir_name(id, 7)), "{id}");
            assert!(valid_id(id), "{id}");
        }
        for id in ["", "v", "x-1", "v-../../etc", "v-a/b", "v-a b", "live-x-r1"] {
            assert!(!valid_id(id), "{id:?}");
        }
    }
}
