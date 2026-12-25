// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The readers of the programme guide's tables and texts.
#![no_main]

use libfuzzer_sys::fuzz_target;
use wms_mpegts::{dvb_text, multiple_string, parse_atsc_eit, parse_eit, parse_mgt};

fuzz_target!(|data: &[u8]| {
    let _ = (parse_eit(data), parse_atsc_eit(data), parse_mgt(data), dvb_text(data), multiple_string(data));
});
