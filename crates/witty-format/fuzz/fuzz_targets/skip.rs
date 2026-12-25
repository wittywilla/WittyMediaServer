// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![no_main]
use libfuzzer_sys::fuzz_target;
use witty_format::{Package, WITTYINFO, convert::skip};

fuzz_target!(|data: &[u8]| {
    let mut p = Package::new(&WITTYINFO);
    let _ = skip::import(&mut p, data);
});
