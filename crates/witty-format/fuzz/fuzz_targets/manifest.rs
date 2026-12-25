// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![no_main]
use libfuzzer_sys::fuzz_target;
use witty_format::Document;

// A bare manifest.
fuzz_target!(|data: &[u8]| {
    let _ = Document::bare(data);
});
