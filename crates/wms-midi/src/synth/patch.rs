// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The voices: what each of General MIDI's 128 instruments is played with.

use super::wave::Wave;

/// How an instrument sounds.
#[derive(Debug, Clone, Copy)]
pub(super) struct Patch {
    pub wave: Wave,
    /// A second oscillator: its pitch against the note, and its strength.
    pub second: (f32, f32),
    /// Phase modulation by a sine: its pitch against the note, and its depth in turns.
    pub fm: (f32, f32),
    /// Seconds to full strength.
    pub attack: f32,
    /// Seconds for the fall towards `sustain` to cover most of the way.
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    /// Low-pass cut-off as a multiple of the note: what it settles at, and what a strike adds.
    pub cutoff: (f32, f32),
    /// Seconds for the added brightness to go.
    pub brightness: f32,
    /// Resonance, 0.5 (none) and up.
    pub q: f32,
    /// Vibrato depth in semitones, once a note has been held a moment.
    pub vibrato: f32,
    pub level: f32,
}

const PLAIN: Patch = Patch {
    wave: Wave::Saw,
    second: (1.0, 0.0),
    fm: (1.0, 0.0),
    attack: 0.005,
    decay: 0.3,
    sustain: 0.7,
    release: 0.12,
    cutoff: (8.0, 0.0),
    brightness: 0.3,
    q: 0.7,
    vibrato: 0.0,
    level: 1.0,
};

const PIANO: Patch = Patch {
    wave: Wave::String,
    second: (1.002, 0.5),
    attack: 0.002,
    decay: 2.5,
    sustain: 0.0,
    release: 0.25,
    cutoff: (4.0, 10.0),
    brightness: 0.6,
    level: 1.2,
    ..PLAIN
};
const ELECTRIC_PIANO: Patch = Patch {
    wave: Wave::Sine,
    fm: (1.0, 0.22),
    attack: 0.002,
    decay: 2.0,
    sustain: 0.1,
    release: 0.3,
    cutoff: (10.0, 6.0),
    ..PLAIN
};
const HARPSICHORD: Patch = Patch {
    wave: Wave::Pulse,
    attack: 0.001,
    decay: 1.2,
    sustain: 0.0,
    release: 0.08,
    cutoff: (8.0, 10.0),
    level: 0.7,
    ..PLAIN
};
const BELL: Patch = Patch {
    wave: Wave::Sine,
    fm: (3.5, 0.3),
    attack: 0.001,
    decay: 2.2,
    sustain: 0.0,
    release: 0.8,
    cutoff: (16.0, 0.0),
    level: 0.9,
    ..PLAIN
};
const MALLET: Patch = Patch {
    wave: Wave::Sine,
    fm: (4.0, 0.12),
    attack: 0.001,
    decay: 0.7,
    sustain: 0.0,
    release: 0.3,
    cutoff: (16.0, 0.0),
    level: 1.1,
    ..PLAIN
};
const ORGAN: Patch = Patch {
    wave: Wave::Organ,
    attack: 0.012,
    sustain: 1.0,
    release: 0.06,
    cutoff: (12.0, 0.0),
    vibrato: 0.05,
    level: 0.8,
    ..PLAIN
};
const ACCORDION: Patch = Patch {
    wave: Wave::Pulse,
    second: (1.006, 0.8),
    attack: 0.04,
    sustain: 0.85,
    release: 0.1,
    cutoff: (6.0, 0.0),
    level: 0.6,
    ..PLAIN
};
const PLUCKED: Patch = Patch {
    wave: Wave::Saw,
    attack: 0.002,
    decay: 1.4,
    sustain: 0.0,
    release: 0.12,
    cutoff: (2.0, 12.0),
    brightness: 0.25,
    level: 0.9,
    ..PLAIN
};
const DRIVEN: Patch = Patch {
    wave: Wave::Square,
    second: (1.498, 0.4),
    decay: 1.0,
    sustain: 0.6,
    cutoff: (5.0, 4.0),
    level: 0.55,
    ..PLAIN
};
const BASS: Patch = Patch {
    wave: Wave::Saw,
    second: (0.5, 0.5),
    attack: 0.004,
    decay: 0.9,
    sustain: 0.35,
    release: 0.1,
    cutoff: (2.5, 6.0),
    brightness: 0.12,
    level: 1.1,
    ..PLAIN
};
const SYNTH_BASS: Patch = Patch { wave: Wave::Square, q: 2.0, cutoff: (2.0, 8.0), level: 0.9, ..BASS };
const SOLO_STRING: Patch = Patch {
    wave: Wave::Saw,
    attack: 0.08,
    sustain: 0.85,
    release: 0.18,
    cutoff: (5.0, 1.0),
    vibrato: 0.2,
    level: 0.75,
    ..PLAIN
};
const STRINGS: Patch =
    Patch { second: (1.007, 1.0), attack: 0.18, release: 0.35, vibrato: 0.1, level: 0.6, ..SOLO_STRING };
const CHOIR: Patch = Patch {
    wave: Wave::Organ,
    second: (1.005, 0.8),
    attack: 0.2,
    release: 0.4,
    cutoff: (4.0, 0.0),
    vibrato: 0.18,
    level: 0.7,
    ..SOLO_STRING
};
const HIT: Patch = Patch { decay: 0.4, sustain: 0.0, attack: 0.005, cutoff: (6.0, 8.0), ..STRINGS };
const TIMPANI: Patch =
    Patch { wave: Wave::Sine, fm: (1.5, 0.18), decay: 1.0, sustain: 0.0, release: 0.4, level: 1.3, ..PLAIN };
const BRASS: Patch = Patch {
    wave: Wave::Saw,
    second: (1.003, 0.5),
    attack: 0.045,
    decay: 0.3,
    sustain: 0.75,
    release: 0.14,
    cutoff: (3.0, 6.0),
    brightness: 0.35,
    q: 1.0,
    vibrato: 0.08,
    level: 0.7,
    ..PLAIN
};
const REED: Patch = Patch {
    wave: Wave::Square,
    second: (2.0, 0.2),
    attack: 0.03,
    sustain: 0.85,
    release: 0.1,
    cutoff: (5.0, 2.0),
    vibrato: 0.15,
    level: 0.6,
    ..PLAIN
};
const PIPE: Patch = Patch {
    wave: Wave::Triangle,
    attack: 0.06,
    sustain: 0.9,
    release: 0.12,
    cutoff: (10.0, 0.0),
    vibrato: 0.18,
    ..PLAIN
};
const SQUARE_LEAD: Patch =
    Patch { wave: Wave::Square, sustain: 0.85, release: 0.1, cutoff: (10.0, 0.0), vibrato: 0.1, level: 0.55, ..PLAIN };
const LEAD: Patch = Patch { wave: Wave::Saw, second: (1.008, 0.7), ..SQUARE_LEAD };
const PAD: Patch = Patch {
    wave: Wave::Saw,
    second: (1.01, 1.0),
    attack: 0.4,
    sustain: 0.8,
    release: 0.8,
    cutoff: (3.0, 2.0),
    brightness: 1.5,
    level: 0.55,
    ..PLAIN
};

/// The patch for a General MIDI program number.
pub(super) fn patch(program: u8) -> &'static Patch {
    match program {
        4 | 5 => &ELECTRIC_PIANO,
        6 | 7 => &HARPSICHORD,
        0..=7 => &PIANO,
        11..=13 => &MALLET,
        15 => &PLUCKED,
        8..=15 => &BELL,
        21..=23 => &ACCORDION,
        16..=23 => &ORGAN,
        29..=31 => &DRIVEN,
        24..=31 => &PLUCKED,
        38 | 39 => &SYNTH_BASS,
        32..=39 => &BASS,
        45 | 46 => &PLUCKED,
        47 => &TIMPANI,
        40..=47 => &SOLO_STRING,
        52..=54 => &CHOIR,
        55 => &HIT,
        48..=55 => &STRINGS,
        56..=63 => &BRASS,
        64..=71 => &REED,
        72..=79 => &PIPE,
        80 => &SQUARE_LEAD,
        81..=87 => &LEAD,
        88..=103 => &PAD,
        104..=111 => &PLUCKED,
        112..=119 => &MALLET,
        _ => &PAD,
    }
}
