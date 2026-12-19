// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Versions the publisher took back.
//!
//! A release can't be taken back from everyone who has seen it, and GitHub is not trusted to say which ones are bad.
//! So the project publishes a signed list of withdrawn versions, as files on a release tagged `withdrawals`. A
//! withdrawn version is never offered, and a server running one says so.
//!
//! The list's serial only goes up, and the highest seen is kept, so someone who controls what GitHub answers can't
//! bring a withdrawn version back by replaying an older list, or by hiding the list.

use std::path::Path;

use ed25519_dalek::VerifyingKey;
use serde::{Deserialize, Serialize};

use crate::{Error, verify::verify_sums, version::valid};

/// The tag of the release that carries the list. It isn't a version, so nothing mistakes it for something to install.
pub const WITHDRAWALS_TAG: &str = "withdrawals";
/// The name inside the signed list, so a module's list can't pass as the server's.
pub const SERVER_NAME: &str = "wittymediaserver";
/// The largest list that is read.
pub const MAX_LIST_BYTES: u64 = 256 << 10;

const MAX_TEXT: usize = 2000;

/// The list's file on that release. Its signature adds `.sig`.
pub fn list_asset() -> String {
    format!("{SERVER_NAME}-withdrawn.json")
}

/// One version taken back, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Withdrawn {
    /// The version.
    pub version: String,
    /// `broken` (warn, and never install it automatically) or `security` (refuse it).
    pub severity: String,
    /// Why, in words people read.
    #[serde(default)]
    pub reason: String,
}

/// A list of withdrawn versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Withdrawals {
    /// Whose list it is.
    pub module: String,
    /// Goes up with every change.
    pub serial: u64,
    /// The versions.
    #[serde(default)]
    pub versions: Vec<Withdrawn>,
}

impl Withdrawals {
    /// Reads and checks a list.
    pub fn parse(bytes: &[u8]) -> Result<Withdrawals, Error> {
        let w: Withdrawals = serde_json::from_slice(bytes)
            .map_err(|e| Error::Unreadable(format!("The list of withdrawn versions can't be read: {e}")))?;
        if w.module.is_empty() || w.serial < 1 || w.versions.len() > 1000 {
            return Err(Error::Unreadable(format!(
                "The list of withdrawn versions of {:?} doesn't make sense.",
                w.module
            )));
        }
        for v in &w.versions {
            if !valid(&v.version) || !matches!(v.severity.as_str(), "broken" | "security") || v.reason.len() > MAX_TEXT
            {
                return Err(Error::Unreadable(format!(
                    "The list of withdrawn versions has an entry for {:?} that can't be read.",
                    v.version
                )));
            }
        }
        Ok(w)
    }

    /// Looks a version up.
    pub fn find(&self, version: &str) -> Option<&Withdrawn> {
        self.versions.iter().find(|v| crate::version::compare(&v.version, version).is_eq())
    }

    /// Why a version was taken back (its reason, else its severity), or `None`.
    pub fn reason(&self, version: &str) -> Option<String> {
        self.find(version).map(|v| if v.reason.is_empty() { v.severity.clone() } else { v.reason.clone() })
    }
}

/// Checks a downloaded list against the keys and against what is already kept. `Ok(Some(list))` is a newer list to
/// keep; `Ok(None)` is one that is not newer (nothing changes).
pub fn take(
    list: &[u8],
    sig: &[u8],
    keys: &[VerifyingKey],
    kept: Option<&Withdrawals>,
) -> Result<Option<Withdrawals>, Error> {
    verify_sums(list, sig, keys).map_err(|_| {
        Error::say("The list of withdrawn versions was ignored: its signature does not match a trusted key.")
    })?;
    let w = Withdrawals::parse(list)?;
    if w.module != SERVER_NAME {
        return Err(Error::Unreadable(format!(
            "The list of withdrawn versions is for {}, not for the server.",
            w.module
        )));
    }
    if kept.is_some_and(|k| w.serial <= k.serial) {
        return Ok(None);
    }
    Ok(Some(w))
}

/// Reads the list kept from earlier checks. Nothing kept, or something that isn't the server's, is `None`.
pub fn load(file: &Path) -> Option<Withdrawals> {
    let bytes = std::fs::read(file).ok()?;
    let w: Withdrawals = serde_json::from_slice(&bytes).ok()?;
    (w.module == SERVER_NAME).then_some(w)
}

/// Keeps the list, written whole and then moved into place.
pub fn save(file: &Path, list: &Withdrawals) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(".new");
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, serde_json::to_vec(list)?)?;
    std::fs::rename(&tmp, file)
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::SigningKey;

    use super::*;
    use crate::verify::sign;

    fn list(serial: u64, versions: &[&str]) -> Vec<u8> {
        let entries: Vec<_> = versions
            .iter()
            .map(|v| serde_json::json!({"version": v, "severity": "security", "reason": "bad"}))
            .collect();
        serde_json::to_vec(&serde_json::json!({"module": SERVER_NAME, "serial": serial, "versions": entries}))
            .expect("json")
    }

    #[test]
    fn a_list_only_goes_forward_and_must_be_signed() {
        let key = SigningKey::from_bytes(&[3u8; 32]);
        let keys = [key.verifying_key()];
        let first = list(2, &["0.1.0"]);
        let kept = take(&first, &sign(&key, &first), &keys, None).expect("ok").expect("new");
        assert_eq!(kept.reason("0.1.0").as_deref(), Some("bad"));
        let older = list(1, &[]);
        assert!(take(&older, &sign(&key, &older), &keys, Some(&kept)).expect("ok").is_none());
        let same = list(2, &[]);
        assert!(take(&same, &sign(&key, &same), &keys, Some(&kept)).expect("ok").is_none());
        let other = SigningKey::from_bytes(&[4u8; 32]);
        assert!(take(&first, &sign(&other, &first), &keys, None).is_err());
        let foreign =
            serde_json::to_vec(&serde_json::json!({"module": "wittyplay", "serial": 9, "versions": []})).expect("json");
        assert!(take(&foreign, &sign(&key, &foreign), &keys, None).is_err());
    }

    #[test]
    fn nonsense_lists_are_refused() {
        for bad in [
            r#"{"module":"","serial":1}"#,
            r#"{"module":"x","serial":0}"#,
            r#"{"module":"x","serial":1,"versions":[{"version":"nope","severity":"broken"}]}"#,
            r#"{"module":"x","serial":1,"versions":[{"version":"1.0.0","severity":"meh"}]}"#,
            "not json",
        ] {
            assert!(Withdrawals::parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_kept_list_survives_a_restart() {
        let dir = tempfile::tempdir().expect("folder");
        let file = dir.path().join("sub").join("update-withdrawn.json");
        let w = Withdrawals::parse(&list(5, &["0.2.0"])).expect("list");
        save(&file, &w).expect("save");
        assert_eq!(load(&file), Some(w));
        std::fs::write(&file, String::from_utf8_lossy(&list(1, &[])).replace(SERVER_NAME, "other")).expect("write");
        assert!(load(&file).is_none());
    }
}
