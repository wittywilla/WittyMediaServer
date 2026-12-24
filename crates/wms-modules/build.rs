// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Hands a build that trusts a test key that key. Any other build has nothing to do here.

#[path = "build/test_key.rs"]
mod test_key;

use std::{env, process::ExitCode};

fn main() -> ExitCode {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=build/test_key.rs");
    if env::var_os("CARGO_FEATURE_TRUST_TEST_KEY").is_none() {
        return ExitCode::SUCCESS;
    }
    for v in [test_key::FILE, "CI", "GITHUB_ACTIONS", "WITTY_RELEASE"] {
        println!("cargo::rerun-if-env-changed={v}");
    }
    let read = |file: &str| {
        println!("cargo::rerun-if-changed={file}");
        std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))
    };
    match test_key::key(&env::var("PROFILE").unwrap_or_default(), |v| env::var(v).ok(), read) {
        Ok(key) => {
            println!("cargo::rustc-env=WITTY_TRUSTED_TEST_KEY={key}");
            println!("cargo::warning=this build trusts modules signed with a test key: never give it to anyone");
            ExitCode::SUCCESS
        }
        Err(why) => {
            println!("cargo::error={why}");
            ExitCode::FAILURE
        }
    }
}
