// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The names a file may hold: of its own members, and of a file beside it.

/// Whether a member's name is safe: letters, digits, space and `. _ -`, at most three folders and 100 characters a
/// part, each part starting with a letter, a digit or `_`, and nothing that climbs out.
pub fn valid_member_name(name: &str) -> bool {
    let part_ok = |p: &str| {
        let b = p.as_bytes();
        (1..=100).contains(&b.len())
            && (b[0].is_ascii_alphanumeric() || b[0] == b'_')
            && b.iter().all(|c| c.is_ascii_alphanumeric() || b" ._-".contains(c))
    };
    !name.contains("..") && name.split('/').count() <= 4 && name.split('/').all(part_ok)
}

/// Whether `beside` names a plain file in the same folder: no path, no drive, nothing hidden.
pub fn valid_beside(name: &str) -> bool {
    (1..=255).contains(&name.chars().count())
        && !name.starts_with('.')
        && !name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_names() {
        for good in ["manifest.json", "images/poster.jpg", "images/titles/04.jpg", "my tool/a b/c_d/e-1.bin"] {
            assert!(valid_member_name(good), "{good}");
        }
        for bad in
            ["", "/a", "a/", "../a", "a/../b", "a..b", "a\\b", ".hidden", "a/.b", " a", "a//b", "a/b/c/d/e", "c:x", "é"]
        {
            assert!(!valid_member_name(bad), "{bad}");
        }
        assert!(!valid_member_name(&"a".repeat(101)));
    }

    #[test]
    fn beside_names() {
        assert!(valid_beside("Lantern Hill (described).m4a"));
        for bad in ["", "..", ".x", "a/b", "a\\b", "c:x", "a\n", "../x"] {
            assert!(!valid_beside(bad), "{bad:?}");
        }
    }
}
