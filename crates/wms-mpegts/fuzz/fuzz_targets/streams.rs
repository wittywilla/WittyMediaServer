// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A whole stream, in pieces, through everything a live source goes through.
#![no_main]

use libfuzzer_sys::fuzz_target;
use wms_mpegts::{Guard, KeyframeStart, PacketProcessor, Steady};

fuzz_target!(|data: &[u8]| {
    let Some((&size, data)) = data.split_first() else { return };
    let (mut guard, mut start, mut steady) = (Guard::new(), KeyframeStart::new(), Steady::new());
    let mut out = Vec::new();
    for piece in data.chunks(usize::from(size).max(1)) {
        guard.inspect(piece);
        start.push(piece, &mut out);
        steady.push(piece, &mut out);
        out.clear();
    }
    let _ = (guard.fatal(), start.picture_type());
});
