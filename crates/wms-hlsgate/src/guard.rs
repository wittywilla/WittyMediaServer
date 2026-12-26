// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looking at the start of a segment before any of it is passed on.

use wms_mpegts::{PACKET_SIZE, PID_NULL, parse_packet};

/// Why a stream is refused when its signal is scrambled.
pub const SCRAMBLED_REASON: &str = "the signal itself is scrambled";

/// Reads the start of a transport stream, as the tuner guard reads a whole one: scrambled when at
/// least half of at least 32 packets are.
pub fn head_is_scrambled(head: &[u8]) -> bool {
    if head.len() < PACKET_SIZE || head[0] != 0x47 {
        return false;
    }
    let (mut seen, mut bad) = (0usize, 0usize);
    for p in head.as_chunks::<PACKET_SIZE>().0 {
        let Some(h) = parse_packet(p) else { continue };
        if h.pid == PID_NULL {
            continue;
        }
        seen += 1;
        if h.scrambled {
            bad += 1;
        }
    }
    seen >= 32 && bad * 2 >= seen
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::ts_data;

    #[test]
    fn scrambled_needs_enough_packets_and_half_of_them() {
        assert!(head_is_scrambled(&ts_data(200, true)));
        assert!(!head_is_scrambled(&ts_data(200, false)));
        assert!(!head_is_scrambled(&ts_data(31, true)));
        assert!(head_is_scrambled(&ts_data(32, true)));
        let mut half = ts_data(16, true);
        half.extend(ts_data(16, false));
        assert!(head_is_scrambled(&half));
        let mut less = ts_data(15, true);
        less.extend(ts_data(17, false));
        assert!(!head_is_scrambled(&less));
        assert!(!head_is_scrambled(b"not a transport stream"));
    }
}
