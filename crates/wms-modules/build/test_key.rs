// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which key a build with the feature `trust-test-key` trusts beside the project's own, or why it can't be built. The
//! build script and its test both read this file.

/// The variable that names the file with the public key. No key is in the repository.
pub const FILE: &str = "WITTY_TEST_KEY_FILE";

/// What says that a build is made to be given out, or could be.
const GIVEN_OUT: [&str; 3] = ["CI", "GITHUB_ACTIONS", "WITTY_RELEASE"];

/// The key for a build of `profile` (Cargo's `PROFILE`), from what `var` and `read` find.
///
/// # Errors
/// The build could be given out, or there is no public key where the variable says.
pub fn key(
    profile: &str,
    var: impl Fn(&str) -> Option<String>,
    read: impl Fn(&str) -> Result<String, String>,
) -> Result<String, String> {
    if profile != "debug" {
        return Err(format!("trust-test-key is for debug builds, and this is a {profile} build"));
    }
    if let Some(v) = GIVEN_OUT.iter().find(|v| var(v).is_some_and(|x| !x.is_empty() && x != "0" && x != "false")) {
        return Err(format!("trust-test-key is for builds on somebody's own computer, and {v} is set"));
    }
    let file =
        var(FILE).filter(|f| !f.is_empty()).ok_or(format!("trust-test-key needs {FILE}, the public key's file"))?;
    let text = read(&file)?;
    let key = text.trim();
    let digits = key.strip_prefix("ed25519:").unwrap_or_default();
    let is_public = digits.len() == 44
        && digits.ends_with('=')
        && digits[..43].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/');
    if is_public { Ok(key.to_owned()) } else { Err(format!("{FILE} names no file with one public key, ed25519:…")) }
}
