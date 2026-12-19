// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Packs `credits.json` (made by `scripts/rust/credits.py`) so the program carries it deflated.

use std::{env, fs, io, io::Write, path::PathBuf};

use flate2::{Compression, write::DeflateEncoder};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=credits.json");
    let own = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default());
    let raw = fs::read(own.join("credits.json"))?;
    let mut packer = DeflateEncoder::new(Vec::new(), Compression::best());
    packer.write_all(&raw)?;
    fs::write(out.join("credits.json.z"), packer.finish()?)
}
