// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A migration file that no crate applies leaves its tables missing on every server.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};

fn files(dir: &Path, ending: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for path in entries.map(|e| e.unwrap().path()) {
        if path.is_dir() {
            files(&path, ending, out);
        } else if path.to_string_lossy().ends_with(ending) {
            out.push(path);
        }
    }
}

#[test]
fn every_migration_file_is_applied_by_its_crate() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut missing = Vec::new();
    let mut seen = 0;
    for entry in fs::read_dir(crates).unwrap() {
        let dir = entry.unwrap().path();
        let (mut migrations, mut sources) = (Vec::new(), Vec::new());
        files(&dir.join("migrations"), ".sql", &mut migrations);
        if migrations.is_empty() {
            continue;
        }
        files(&dir.join("src"), ".rs", &mut sources);
        let code: String = sources.iter().map(|p| fs::read_to_string(p).unwrap()).collect();
        for file in migrations {
            seen += 1;
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            if !code.contains(&format!("migrations/{name}\"")) {
                missing.push(file);
            }
        }
    }
    assert!(seen > 0);
    assert!(missing.is_empty(), "not in their crate's list: {missing:?}");
}
