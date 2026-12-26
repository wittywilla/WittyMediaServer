// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![no_main]
use libfuzzer_sys::fuzz_target;
use witty_format::archive::cleaned_member;

// A picture somebody puts in: cleaned, and clean the second time.
fuzz_target!(|data: &[u8]| {
    for name in ["images/a.jpg", "images/a.png", "images/a.webp"] {
        if let Ok(once) = cleaned_member(name, data.to_vec()) {
            assert_eq!(cleaned_member(name, once.clone()).as_ref(), Ok(&once));
        }
    }
});
