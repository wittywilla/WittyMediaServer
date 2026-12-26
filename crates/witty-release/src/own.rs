// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Finds the home folder of whoever builds in what they are about to give away: a compiler writes the paths it worked
//! with into programs, and a home folder's path says a person's name.

use std::path::Path;

/// Whose names say nothing: the accounts of build machines.
const NOBODY: [&str; 5] = ["root", "runner", "runneradmin", "build", "builder"];

/// The end of the home folder's path, as it is looked for: `users/someone`. None when it says nobody's name.
fn wanted(home: &Path) -> Option<String> {
    let names: Vec<String> = home.iter().map(|n| n.to_string_lossy().to_lowercase()).collect();
    let [.., above, name] = names.as_slice() else { return None };
    (!NOBODY.contains(&name.as_str()) && above.len() > 1).then(|| format!("{above}/{name}"))
}

/// Whether what is looked for stands at the start of these bytes: in any case, with either kind of slash, one or
/// doubled, and with one byte a letter or two.
fn stands(bytes: &[u8], wanted: &str) -> bool {
    let mut at = bytes.iter().copied().filter(|b| *b != 0).peekable();
    for want in wanted.bytes() {
        let Some(got) = at.next() else { return false };
        if want == b'/' {
            if got != b'/' && got != b'\\' {
                return false;
            }
            while at.next_if(|b| matches!(b, b'/' | b'\\')).is_some() {}
        } else if got.to_ascii_lowercase() != want {
            return false;
        }
    }
    // A longer name is another's.
    !at.next().is_some_and(|b| b.is_ascii_alphanumeric())
}

/// Whether this file's content names the home folder.
pub fn named_in(content: &[u8], home: &Path) -> bool {
    let Some(wanted) = wanted(home) else { return false };
    let first = wanted.as_bytes()[0];
    content.iter().enumerate().any(|(n, b)| {
        b.to_ascii_lowercase() == first
            // It follows a slash: `users/someone` in an address of the web doesn't stand alone.
            && content[..n].iter().rev().find(|b| **b != 0).is_some_and(|b| matches!(b, b'/' | b'\\'))
            && stands(&content[n..content.len().min(n + 512)], &wanted)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_home_folder_is_found_however_it_is_written() {
        let home = Path::new("/Users/someone");
        let wide: Vec<u8> = r"C:\Users\Someone\.cargo".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let found: [&[u8]; 5] = [
            b"\x7fELF..at /Users/someone/.cargo/registry/src/x.rs",
            br"C:\Users\SomeOne\.cargo",
            br#"{"at":"C:\\Users\\someone\\x"}"#,
            b"/c/users/someone",
            &wide,
        ];
        for content in found {
            assert!(named_in(content, home), "{}", String::from_utf8_lossy(content));
        }
        for content in [&b"/Users/someoneelse/x"[..], b"/build/cargo/registry", b"users/someone", b"", b"/Users/"] {
            assert!(!named_in(content, home), "{}", String::from_utf8_lossy(content));
        }
        assert!(!named_in(b"/home/runner/work", Path::new("/home/runner")), "a build machine's is nobody's");
        assert!(!named_in(b"/root/x", Path::new("/root")));
    }
}
