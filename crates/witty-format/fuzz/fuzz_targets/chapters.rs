// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![no_main]
use libfuzzer_sys::fuzz_target;
use witty_format::{Package, WITTYINFO, convert::chapters};

fuzz_target!(|data: &[u8]| {
    for found in [chapters::ffmetadata(data), chapters::matroska(data)].into_iter().flatten() {
        let _ = chapters::import(&mut Package::new(&WITTYINFO), &found.0);
    }
});
