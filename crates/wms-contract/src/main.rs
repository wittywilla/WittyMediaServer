// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Generates this repository's code from its contract.
//!
//! ```bash
//! cargo run -p wms-contract            # write the code
//! cargo run -p wms-contract -- --check # fail if it's out of date
//! ```

use std::{path::Path, process::ExitCode};

use witty_doc::Doc;
use witty_gen::client_api;

mod load;

fn main() -> ExitCode {
    let check = std::env::args().any(|a| a == "--check");
    match run(check) {
        Ok(stale) if stale.is_empty() => ExitCode::SUCCESS,
        Ok(stale) if check => {
            eprintln!("Out of date: {}. Run `cargo run -p wms-contract`.", stale.join(", "));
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
fn run(check: bool) -> Result<Vec<String>, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let document = load::load(&root.join("api/client"))?;
    let mut json = serde_json::to_string_pretty(&document).map_err(|e| e.to_string())?;
    json.push('\n');
    let api = Doc::load_contract(&json)?;
    let files = [
        ("crates/witty-client-api/src/types.generated.rs", client_api::types(&api)?),
        ("crates/witty-client-api/src/calls.generated.rs", client_api::calls(&api)?),
        ("crates/wms-api/src/server.generated.rs", client_api::server(&api)?),
        ("web/src/app/api/client.generated.ts", client_api::typescript(&api)?),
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
                std::fs::write(&path, text).map_err(|e| format!("{name}: {e}"))?;
            }
        }
    }
    Ok(changed)
}
