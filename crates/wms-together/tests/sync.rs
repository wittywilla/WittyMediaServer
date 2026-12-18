// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The arithmetic every player does: clock agreement and keeping in step.

#![allow(clippy::unwrap_used)]

use wms_together::{
    RoomState,
    sync::{Sample, Step, best_offset, clock_offset, correct},
};

#[test]
fn clock_offset_is_ntps_sum() {
    for (name, t, offset, rtt) in [
        // The server's clock is 5000 ms ahead; 40 ms each way; it took 10 ms to answer.
        ("even path", (1000.0, 6040.0, 6050.0, 1090.0), 5000.0, 80.0),
        // The client's clock is ahead of the server's.
        ("client ahead", (9000.0, 2030.0, 2030.0, 9060.0), -7000.0, 60.0),
        // Same clocks, nothing on the wire.
        ("no delay", (500.0, 500.0, 500.0, 500.0), 0.0, 0.0),
        // 100 ms out and 20 back: the sum can't know, and is out by half the difference.
        ("uneven path", (0.0, 100.0, 100.0, 120.0), 40.0, 120.0),
    ] {
        assert_eq!(clock_offset(t.0, t.1, t.2, t.3), (offset, rtt), "{name}");
    }
}

#[test]
fn best_offset_trusts_the_quickest_ping() {
    // True offset 5000. The slow ping was held up on the way out and misleads by 200.
    let s = |t0, t1, t2, t3| Sample { t0, t1, t2, t3 };
    let samples = [
        s(0.0, 5450.0, 5450.0, 500.0),     // rtt 500, says 5200
        s(1000.0, 6020.0, 6021.0, 1041.0), // rtt 40, says 5000
        s(2000.0, 7100.0, 7100.0, 2150.0), // rtt 150, says 5025
        s(3000.0, 8000.0, 8000.0, 2990.0), // came back before it left: ignored
        s(f64::NAN, 1.0, 1.0, 1.0),
    ];
    assert_eq!(best_offset(&samples), Some((5000.0, 40.0)));
    assert_eq!(best_offset(&[]), None, "an offset from no pings");
    assert_eq!(best_offset(&samples[3..]), None, "an offset from pings that make no sense");
}

#[test]
fn correct_keeps_players_in_step() {
    let still = Step { rate: 1.0, seek_by: 0.0 };
    for (behind, nudging, want) in [
        (0.0, false, still),
        (0.1, false, still),
        (-0.1, false, still),
        (0.2, false, Step { rate: 1.03, seek_by: 0.0 }),
        (-0.2, false, Step { rate: 0.97, seek_by: 0.0 }),
        // Once nudging it carries on past "close enough to leave alone", to "settled".
        (0.1, true, Step { rate: 1.03, seek_by: 0.0 }),
        (-0.05, true, Step { rate: 0.97, seek_by: 0.0 }),
        (0.03, true, still),
        (2.9, false, Step { rate: 1.03, seek_by: 0.0 }),
        (3.0, false, Step { rate: 1.0, seek_by: 3.0 }),
        (-45.0, true, Step { rate: 1.0, seek_by: -45.0 }),
    ] {
        assert_eq!(correct(behind, nudging), want, "behind {behind} nudging {nudging}");
    }
}

#[test]
fn position_at() {
    let mut s = RoomState {
        rev: 1,
        seq: 0,
        item_id: 1,
        index: 0,
        position_sec: 60.0,
        at_ms: 10_000,
        paused: false,
        waiting: false,
        rate: 1.0,
    };
    for (ms, want) in [(9_000, 60.0), (10_000, 60.0), (10_500, 60.5), (70_000, 120.0)] {
        assert_eq!(s.position_at(ms), want, "at {ms}");
    }
    s.rate = 1.5;
    assert_eq!(s.position_at(12_000), 63.0);
    s.paused = true;
    assert_eq!(s.position_at(99_000), 60.0);
    s.paused = false;
    s.waiting = true;
    assert_eq!(s.position_at(99_000), 60.0);
}
