// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The synthesiser: sixteen channels, their controls, and the voices that sound.

mod drums;
mod patch;
mod voice;
mod wave;

use crate::song::Action;
use voice::Voice;

/// The most notes sounding at once. Past it, the least missed one gives way.
pub const MAX_VOICES: usize = 64;
/// The most frames made with one setting of the envelopes' filters and pitches.
pub(crate) const BLOCK: usize = 64;
/// The channel General MIDI keeps for drums (the tenth).
const DRUMS: u8 = 9;

/// What a channel's controls are set to.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Channel {
    pub program: u8,
    pub volume: u8,
    pub expression: u8,
    pub pan: u8,
    pub modulation: u8,
    pub pedal: bool,
    /// -1 to just under 1.
    pub bend: f32,
    /// Semitones and cents the full bend moves.
    pub range: (u8, u8),
    /// The registered parameter being set.
    rpn: (u8, u8),
}

impl Default for Channel {
    fn default() -> Channel {
        Channel {
            program: 0,
            volume: 100,
            expression: 127,
            pan: 64,
            modulation: 0,
            pedal: false,
            bend: 0.0,
            range: (2, 0),
            rpn: (127, 127),
        }
    }
}

impl Channel {
    /// Semitones the pitch wheel moves the channel now.
    pub fn bend_semitones(&self) -> f32 {
        self.bend * (f32::from(self.range.0) + f32::from(self.range.1) / 100.0)
    }
}

pub(crate) struct Synth {
    channels: [Channel; 16],
    voices: Vec<Voice>,
}

impl Synth {
    pub fn new() -> Synth {
        Synth { channels: [Channel::default(); 16], voices: Vec::with_capacity(MAX_VOICES) }
    }

    pub fn apply(&mut self, channel: u8, action: Action) {
        let ch = &mut self.channels[usize::from(channel & 15)];
        match action {
            Action::On { key, velocity } => self.note_on(channel & 15, key, velocity),
            Action::Off { key } => {
                let pedal = ch.pedal;
                for v in self.voices.iter_mut().filter(|v| v.channel == channel && v.key == key) {
                    v.let_go(pedal);
                }
            }
            Action::Program(p) => ch.program = p,
            Action::Bend(b) => ch.bend = f32::from(b) / 8192.0,
            Action::Control { number, value } => self.control(channel & 15, number, value),
        }
    }

    fn control(&mut self, channel: u8, number: u8, value: u8) {
        let ch = &mut self.channels[usize::from(channel)];
        match number {
            1 => ch.modulation = value,
            6 if ch.rpn == (0, 0) => ch.range.0 = value.min(24),
            38 if ch.rpn == (0, 0) => ch.range.1 = value.min(99),
            7 => ch.volume = value,
            10 => ch.pan = value,
            11 => ch.expression = value,
            64 => {
                ch.pedal = value >= 64;
                if !ch.pedal {
                    self.lift_pedal(channel);
                }
            }
            98 | 99 => ch.rpn = (127, 127),
            100 => ch.rpn.1 = value,
            101 => ch.rpn.0 = value,
            // All sound off.
            120 => self.voices.retain(|v| v.channel != channel),
            // Reset all controllers.
            121 => {
                *ch = Channel {
                    program: ch.program,
                    volume: ch.volume,
                    pan: ch.pan,
                    range: ch.range,
                    ..Channel::default()
                };
                self.lift_pedal(channel);
            }
            // All notes off (and the mode changes, which imply it).
            123..=127 => {
                let pedal = ch.pedal;
                for v in self.voices.iter_mut().filter(|v| v.channel == channel) {
                    v.let_go(pedal);
                }
            }
            _ => {}
        }
    }

    fn lift_pedal(&mut self, channel: u8) {
        for v in self.voices.iter_mut().filter(|v| v.channel == channel) {
            v.lift_pedal();
        }
    }

    fn note_on(&mut self, channel: u8, key: u8, velocity: u8) {
        let ch = self.channels[usize::from(channel)];
        let voice = if channel == DRUMS {
            if let Some(group) = drums::choke_group(key) {
                for v in self.voices.iter_mut().filter(|v| v.channel == DRUMS) {
                    v.choke(group);
                }
            }
            Voice::drum(key, velocity)
        } else {
            // A key struck again lets the last strike go.
            for v in self.voices.iter_mut().filter(|v| v.channel == channel && v.key == key) {
                v.let_go(ch.pedal);
            }
            Voice::note(channel, key, velocity, ch.program)
        };
        if self.voices.len() >= MAX_VOICES {
            // The quietest of those let go, or else the oldest.
            let quietest = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| v.released())
                .min_by(|a, b| a.1.loudness().total_cmp(&b.1.loudness()));
            let out = quietest.map_or(0, |(i, _)| i);
            self.voices.remove(out);
        }
        self.voices.push(voice);
    }

    /// Lets every key and pedal go.
    pub fn release_all(&mut self) {
        for ch in &mut self.channels {
            ch.pedal = false;
        }
        for v in &mut self.voices {
            v.let_go(false);
            v.lift_pedal();
        }
    }

    /// The next `out.len()` frames, at most [`BLOCK`] of them.
    pub fn render(&mut self, out: &mut [[i16; 2]]) {
        let mut mix = [[0f32; 2]; BLOCK];
        let mix = &mut mix[..out.len()];
        let channels = &self.channels;
        self.voices.retain_mut(|v| v.render(&channels[usize::from(v.channel)], mix));
        for (to, from) in out.iter_mut().zip(mix.iter()) {
            *to = [sample(from[0]), sample(from[1])];
        }
    }

    #[cfg(test)]
    pub fn voices(&self) -> usize {
        self.voices.len()
    }
}

/// To 16 bits, with a soft knee: many notes at once get louder without breaking up.
fn sample(x: f32) -> i16 {
    const KNEE: f32 = 0.7;
    let a = x.abs();
    let a = if a <= KNEE { a } else { KNEE + (1.0 - KNEE) * ((a - KNEE) / (1.0 - KNEE)).tanh() };
    (a.copysign(x) * 32767.0) as i16
}
