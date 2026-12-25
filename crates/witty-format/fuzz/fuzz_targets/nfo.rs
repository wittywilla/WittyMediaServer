// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![no_main]
use libfuzzer_sys::fuzz_target;
use witty_format::{Package, WITTYINFO, convert::nfo};

fuzz_target!(|data: &[u8]| {
    let mut p = Package::new(&WITTYINFO);
    let _ = nfo::import(&mut p, data);
});
