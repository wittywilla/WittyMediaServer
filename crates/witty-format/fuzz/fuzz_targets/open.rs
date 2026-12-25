// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![no_main]
use libfuzzer_sys::fuzz_target;
use witty_format::{Document, Package};

// The container: a file as it comes, opened, loaded whole and written again.
fuzz_target!(|data: &[u8]| {
    let _ = Document::open(std::io::Cursor::new(data));
    if let Ok(p) = Package::load(data)
        && let Ok(bytes) = p.to_bytes()
    {
        Package::load(&bytes).expect("what was written is read again");
    }
});
