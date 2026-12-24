// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A build that trusts a test key can't be one that is given out, and nothing that makes those asks for it.

#![allow(clippy::unwrap_used)]

#[path = "../build/test_key.rs"]
mod test_key;

use std::path::Path;

const KEY: &str = "ed25519:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

fn built(profile: &str, set: &[(&str, &str)], file: &str) -> Result<String, String> {
    let var = |v: &str| set.iter().find(|(n, _)| *n == v).map(|(_, x)| (*x).to_owned());
    test_key::key(profile, var, |_| Ok(file.to_owned()))
}

#[test]
fn only_a_debug_build_on_ones_own_computer_trusts_a_test_key() {
    let file = (test_key::FILE, "/somewhere/key.pub");
    assert_eq!(built("debug", &[file], &format!("{KEY}\n")).unwrap(), KEY);
    // Alpha, beta, stable, testing and nightly builds are all release builds, and are made where these are set.
    assert!(built("release", &[file], KEY).is_err());
    assert!(built("", &[file], KEY).is_err());
    for v in ["CI", "GITHUB_ACTIONS", "WITTY_RELEASE"] {
        assert!(built("debug", &[file, (v, "true")], KEY).is_err(), "{v}");
    }
    assert!(built("debug", &[], KEY).is_err(), "it isn't told which");
    for bad in ["", "ed25519:", "ed25519:short=", &format!("{KEY}\n{KEY}"), &KEY.replace('=', "A"), &KEY[8..]] {
        assert!(built("debug", &[file], bad).is_err(), "{bad:?}");
    }
}

#[test]
fn nothing_that_makes_builds_for_others_asks_for_it() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut looked = 0;
    let mut folders = vec![root.join(".github"), root.join("scripts")];
    let mut files = vec![root.join("Dockerfile")];
    while let Some(folder) = folders.pop() {
        for e in std::fs::read_dir(folder).unwrap().map(Result::unwrap) {
            let kind = e.file_type().unwrap();
            if kind.is_dir() {
                folders.push(e.path());
            } else if kind.is_file() {
                files.push(e.path());
            }
        }
    }
    for f in files {
        let text = String::from_utf8_lossy(&std::fs::read(&f).unwrap()).into_owned();
        assert!(!["trust-test-key", "WITTY_TEST_KEY_FILE"].iter().any(|w| text.contains(w)), "{}", f.display());
        looked += 1;
    }
    assert!(looked > 20);
    for toml in ["crates/wms-modules/Cargo.toml", "crates/wms-server/Cargo.toml"] {
        let text = std::fs::read_to_string(root.join(toml)).unwrap();
        assert!(!text.contains("default = "), "{toml} turns no feature on by itself");
    }
}
