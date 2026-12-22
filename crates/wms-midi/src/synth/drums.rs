// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The drum kit on the tenth channel: each key is a tone that drops, filtered noise, or both.

/// What the noise is filtered to.
#[derive(Debug, Clone, Copy)]
pub(super) enum Band {
    Above,
    Around,
}

/// How one drum sounds.
#[derive(Debug, Clone, Copy)]
pub(super) struct Drum {
    /// The tone's pitch at the strike and where it settles, its strength, and seconds to die away.
    pub tone: (f32, f32, f32, f32),
    /// The noise's filter, its frequency, its strength, and seconds to die away.
    pub noise: (Band, f32, f32, f32),
    /// Extra strikes of the noise, 10 ms apart: a hand clap.
    pub claps: u8,
    /// 0 left, 127 right.
    pub pan: u8,
}

const fn drum(tone: (f32, f32, f32, f32), noise: (Band, f32, f32, f32)) -> Drum {
    Drum { tone, noise, claps: 0, pan: 64 }
}

const NO_TONE: (f32, f32, f32, f32) = (0.0, 0.0, 0.0, 0.0);

/// The drum a key strikes, by General MIDI's percussion map.
pub(super) fn kit(key: u8) -> Drum {
    use Band::{Above, Around};
    let tom = |hz: f32, pan| Drum { pan, ..drum((hz * 1.5, hz, 1.0, 0.35), (Around, hz * 6.0, 0.15, 0.08)) };
    let hat = |decay| Drum { pan: 80, ..drum(NO_TONE, (Above, 8000.0, 0.45, decay)) };
    let cymbal = |hz, decay, pan| Drum { pan, ..drum(NO_TONE, (Above, hz, 0.45, decay)) };
    let block = |hz: f32, decay, pan| Drum { pan, ..drum((hz, hz, 0.7, decay), (Around, hz, 0.2, 0.01)) };
    match key {
        35 | 36 => drum((140.0, 48.0, 1.5, 0.3), (Around, 3000.0, 0.15, 0.008)),
        37 => block(1700.0, 0.03, 56),
        38 | 40 => drum((260.0, 180.0, 0.6, 0.12), (Above, 1800.0, 0.7, 0.18)),
        39 => Drum { claps: 3, ..drum(NO_TONE, (Around, 1200.0, 1.2, 0.14)) },
        41 => tom(80.0, 40),
        43 => tom(100.0, 50),
        45 => tom(125.0, 60),
        47 => tom(155.0, 68),
        48 => tom(190.0, 78),
        50 => tom(230.0, 88),
        42 | 44 => hat(0.05),
        46 => hat(0.4),
        49 | 57 => cymbal(5000.0, 1.4, 44),
        51 | 59 => Drum { pan: 84, ..drum((3400.0, 3400.0, 0.12, 0.8), (Above, 7000.0, 0.25, 0.7)) },
        52 | 55 => cymbal(3500.0, 0.8, 84),
        53 => block(2600.0, 0.5, 84),
        54 | 69 | 70 | 82 => cymbal(6500.0, 0.12, 76),
        56 => block(560.0, 0.25, 70),
        60..=64 => tom(420.0 - f32::from(key - 60) * 55.0, 50 + (key - 60) * 8),
        75..=77 => block(2200.0 - f32::from(key - 75) * 500.0, 0.05, 72),
        _ => block(300.0 + f32::from(key) * 8.0, 0.08, 64),
    }
}

/// Keys that cut each other off: an open hat stops when it is closed.
pub(super) fn choke_group(key: u8) -> Option<u8> {
    match key {
        42 | 44 | 46 => Some(1),
        _ => None,
    }
}
