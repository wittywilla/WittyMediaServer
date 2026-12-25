// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! One packet, and what is read of its header and its PES.
#![no_main]

use libfuzzer_sys::fuzz_target;
use wms_mpegts::{Demux, decodable_start, parse_packet, pes_header, pes_payload, pes_pts, random_access};

fuzz_target!(|data: &[u8]| {
    let _ = (pes_header(data), pes_pts(data), random_access(data));
    if let Some((&typ, rest)) = data.split_first() {
        let _ = pes_payload(rest).map(|p| decodable_start(typ, p));
    }
    // Every packet of the input, as sections of its own PID.
    let mut demux = Demux::new(&[]);
    for p in data.chunks_exact(188) {
        if let Some(h) = parse_packet(p) {
            demux.add(h.pid);
            demux.feed(&h, |_, _| {});
        }
    }
});
