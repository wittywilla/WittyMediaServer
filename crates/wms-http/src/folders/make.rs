// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Making a new folder for an administrator. Nothing that is there is ever replaced.

use std::{fs, io::ErrorKind};

use super::{Refused, places, plain};

/// The longest name most file systems take, in bytes.
const NAME_BYTES: usize = 255;

/// Why a folder wasn't made.
#[derive(Debug, PartialEq)]
pub(crate) enum NotMade {
    /// The folder it was to be made in.
    Parent(Refused),
    Name(&'static str),
    Exists,
    ReadOnly,
    Denied(String),
    Failed(String),
}

/// Why `name` can't be a new folder's name, if it can't: it has to be one plain part of a path.
fn wrong_name(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("Give the folder a name.")
    } else if name.len() > NAME_BYTES {
        Some("That name is too long.")
    } else if name.contains(['/', '\\']) {
        Some("A name can't have / or \\ in it.")
    } else if name.starts_with('.') {
        Some("A name can't start with a dot: such folders are hidden.")
    } else if name.chars().any(char::is_control) {
        Some("A name can't have line breaks or other control characters in it.")
    } else if name.chars().any(turns_text) {
        Some("A name can't have characters in it that turn the direction of text.")
    } else if cfg!(windows) && a_device(name) {
        Some("Windows keeps that name for itself.")
    } else if cfg!(windows) && (name.contains([':', '*', '?', '"', '<', '>', '|']) || name.ends_with(['.', ' '])) {
        Some("Windows doesn't allow : * ? \" < > | in a name, or a dot or space at its end.")
    } else {
        None
    }
}

/// Characters that turn the text around them, so that a name reads as another one.
fn turns_text(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Whether Windows takes a name for one of its devices, whatever its ending: `con`, `NUL.txt`, `com1`.
fn a_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ').to_ascii_uppercase();
    let numbered = |s: &str| {
        let mut rest = s.chars();
        matches!((rest.next(), rest.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
    };
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|d| stem.strip_prefix(d).is_some_and(numbered))
}

/// Makes the folder `name` in `parent`, and says its whole path.
pub(crate) fn make(parent: &str, name: &str) -> Result<String, NotMade> {
    if let Some(why) = wrong_name(name) {
        return Err(NotMade::Name(why));
    }
    let to = super::folder(parent).map_err(NotMade::Parent)?.join(name);
    let shown = plain(to.to_str().ok_or(NotMade::Parent(Refused::NotText))?);
    fs::create_dir(&to).map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => NotMade::Exists,
        ErrorKind::ReadOnlyFilesystem => NotMade::ReadOnly,
        ErrorKind::PermissionDenied => NotMade::Denied(format!(
            "The server runs as {} and isn't allowed to write there. Give that user write access to the folder, or \
             run the container or service as the folder's owner.",
            places::server_user()
        )),
        ErrorKind::InvalidFilename => NotMade::Name("This drive doesn't allow that name."),
        _ => NotMade::Failed(e.to_string()),
    })?;
    Ok(shown)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_plain_part_of_a_path() {
        let long = "a".repeat(NAME_BYTES + 1);
        for name in [
            "",
            "  ",
            ".",
            "..",
            ".hidden",
            "a/b",
            "/a",
            "a\\b",
            "a\nb",
            "a\0b",
            "a\u{202e}b",
            "\u{2067}a",
            long.as_str(),
        ] {
            assert!(wrong_name(name).is_some(), "{name:?}");
        }
        for name in ["Films", "My Films (new)", "a..b", "Ærø"] {
            assert_eq!(wrong_name(name), None, "{name}");
        }
    }

    #[test]
    fn windows_devices_are_known_whatever_their_ending() {
        for name in ["con", "NUL.txt", "Aux .mkv", "com1", "LPT9.tar.gz", "COM¹", "conin$"] {
            assert!(a_device(name), "{name}");
            assert_eq!(wrong_name(name).is_some(), cfg!(windows), "{name}");
        }
        for name in ["Concert", "com", "com10", "console", "Lpt", "my con", "nul2"] {
            assert!(!a_device(name), "{name}");
        }
    }

    #[test]
    fn a_folder_is_made_once_and_replaces_nothing() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().to_str().unwrap();
        let made = make(parent, "New").unwrap();
        assert!(std::path::Path::new(&made).is_dir());
        assert_eq!(make(parent, "New"), Err(NotMade::Exists));
        fs::write(root.path().join("file"), "x").unwrap();
        assert_eq!(make(parent, "file"), Err(NotMade::Exists));
        assert_eq!(fs::read_to_string(root.path().join("file")).unwrap(), "x");
        assert_eq!(make("relative", "New"), Err(NotMade::Parent(Refused::NotAbsolute)));
        let gone = root.path().join("gone");
        assert_eq!(make(gone.to_str().unwrap(), "New"), Err(NotMade::Parent(Refused::Missing)));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_the_server_cant_write_in_says_so() {
        use std::os::unix::fs::PermissionsExt;
        if rustix::process::geteuid().is_root() {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o500)).unwrap();
        let why = make(root.path().to_str().unwrap(), "New");
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(why, Err(NotMade::Denied(words)) if words.contains("(ID ")));
    }
}
