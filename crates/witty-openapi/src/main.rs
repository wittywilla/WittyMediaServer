// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Generates this repository's code from its contract.
//!
//! ```bash
//! cargo run -p witty-openapi            # write the code
//! cargo run -p witty-openapi -- --check # fail if it's out of date
//! ```

use std::{path::Path, process::ExitCode};

use witty_openapi::{Api, Error, client, load, server, types};

fn main() -> ExitCode {
    let check = std::env::args().any(|a| a == "--check");
    match run(check) {
        Ok(stale) if stale.is_empty() => ExitCode::SUCCESS,
        Ok(stale) if check => {
            eprintln!("Out of date: {}. Run `cargo run -p witty-openapi`.", stale.join(", "));
            ExitCode::FAILURE
        }
        Ok(written) => {
            println!("Wrote {}", written.join(", "));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// Writes each file that changed, or only names it when checking.
fn run(check: bool) -> Result<Vec<String>, Error> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let document = load(&root.join("api/client"))?;
    let api = Api::parse(&document)?;
    let mut json = serde_json::to_string_pretty(&document).unwrap_or_default();
    json.push('\n');
    let files = [
        ("crates/witty-client-api/src/types.generated.rs", types(&api)?),
        ("crates/witty-client-api/src/calls.generated.rs", client(&api)?),
        ("crates/wms-api/src/server.generated.rs", server(&api)?),
        ("crates/wms-api/src/contract.generated.json", json),
    ];
    let mut changed = Vec::new();
    for (name, text) in files {
        let path = root.join(name);
        // Git may check files out with Windows line endings.
        let now = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
        if now != text {
            changed.push(name.to_owned());
            if !check {
                std::fs::write(&path, text).map_err(|source| Error::Io { path: name.into(), source })?;
            }
        }
    }
    Ok(changed)
}
