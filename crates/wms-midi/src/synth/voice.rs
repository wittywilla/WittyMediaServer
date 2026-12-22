// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! One note or drum sounding.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::drums::{self, Band, Drum};
use super::patch::{Patch, patch};
use super::wave::{self, Wave};
use super::{Channel, DRUMS};
use crate::SAMPLE_RATE;

const RATE: f32 = SAMPLE_RATE as f32;
/// Below this a fading voice is over.
const SILENT: f32 = 1e-4;
/// The strength of one voice in the mix.
const HEADROOM: f32 = 0.22;
const VIBRATO_HZ: f32 = 5.5;
/// Frames a note is held before its vibrato starts.
const VIBRATO_AFTER: u32 = SAMPLE_RATE * 3 / 10;

pub(super) struct Voice {
    pub channel: u8,
    pub key: u8,
    velocity: f32,
    /// The key is down.
    held: bool,
    /// The key is up, but the pedal keeps the note.
    pedalled: bool,
    age: u32,
    /// Left and right strength at the end of the last block.
    gain: Option<[f32; 2]>,
    sound: Sound,
}

enum Sound {
    Note(Tone),
    Drum(Box<Hit>),
}

struct Tone {
    patch: &'static Patch,
    phase: [u32; 3],
    env: f32,
    attacking: bool,
    /// What is left of the strike's added brightness.
    bright: f32,
    filter: Filter,
}

struct Hit {
    drum: Drum,
    phase: u32,
    sweep: f32,
    tone: f32,
    noise: f32,
    random: u32,
    filter: Filter,
    choked: bool,
}

/// A two-pole state-variable filter (the trapezoidal form, stable at any cut-off).
#[derive(Default, Clone, Copy)]
struct Filter {
    s1: f32,
    s2: f32,
}

#[derive(Clone, Copy)]
struct Coefficients {
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
}

impl Coefficients {
    fn new(hz: f32, q: f32) -> Coefficients {
        let g = (PI * hz.clamp(20.0, RATE * 0.45) / RATE).tan();
        let k = 1.0 / q;
        let a1 = 1.0 / (1.0 + g * (g + k));
        Coefficients { a1, a2: g * a1, a3: g * g * a1, k }
    }
}

impl Filter {
    /// The low, band and high parts of `x`.
    #[inline]
    fn run(&mut self, c: Coefficients, x: f32) -> (f32, f32, f32) {
        let v3 = x - self.s2;
        let band = c.a1 * self.s1 + c.a2 * v3;
        let low = self.s2 + c.a2 * self.s1 + c.a3 * v3;
        self.s1 = 2.0 * band - self.s1;
        self.s2 = 2.0 * low - self.s2;
        (low, band, x - c.k * band - low)
    }
}

/// The factor each frame that takes a value most of the way (to 1%) in `seconds`.
fn fall(seconds: f32) -> f32 {
    (-4.6 / (seconds.max(0.001) * RATE)).exp()
}

fn hz(semitone: f32) -> f32 {
    440.0 * ((semitone - 69.0) / 12.0).exp2()
}

impl Voice {
    fn new(channel: u8, key: u8, velocity: u8, sound: Sound) -> Voice {
        // General MIDI's curve: loudness goes with the square.
        let velocity = (f32::from(velocity) / 127.0).powi(2);
        Voice { channel, key, velocity, held: true, pedalled: false, age: 0, gain: None, sound }
    }

    pub fn note(channel: u8, key: u8, velocity: u8, program: u8) -> Voice {
        let tone = Tone {
            patch: patch(program),
            phase: [0; 3],
            env: 0.0,
            attacking: true,
            bright: 1.0,
            filter: Filter::default(),
        };
        Voice::new(channel, key, velocity, Sound::Note(tone))
    }

    pub fn drum(key: u8, velocity: u8) -> Voice {
        let hit = Hit {
            drum: drums::kit(key),
            phase: 0,
            sweep: 1.0,
            tone: 1.0,
            noise: 1.0,
            // The same drum makes the same noise every time.
            random: u32::from(key).wrapping_mul(0x9E37_79B1) | 1,
            filter: Filter::default(),
            choked: false,
        };
        Voice::new(DRUMS, key, velocity, Sound::Drum(Box::new(hit)))
    }

    /// The key comes up. Drums ring on regardless.
    pub fn let_go(&mut self, pedal: bool) {
        if self.held && matches!(self.sound, Sound::Note(_)) {
            self.held = false;
            self.pedalled = pedal;
        }
    }

    pub fn lift_pedal(&mut self) {
        self.pedalled = false;
    }

    /// Cuts short a drum of the same group.
    pub fn choke(&mut self, group: u8) {
        if let Sound::Drum(hit) = &mut self.sound
            && drums::choke_group(self.key) == Some(group)
        {
            hit.choked = true;
        }
    }

    pub fn released(&self) -> bool {
        !self.held && !self.pedalled
    }

    pub fn loudness(&self) -> f32 {
        self.velocity
            * match &self.sound {
                Sound::Note(t) => t.env,
                Sound::Drum(h) => h.tone.max(h.noise),
            }
    }

    /// Adds the voice to `mix`. False once there is nothing more to hear.
    pub fn render(&mut self, ch: &Channel, mix: &mut [[f32; 2]]) -> bool {
        let loud = |v: u8| (f32::from(v) / 127.0).powi(2);
        let (level, pan) = match &self.sound {
            Sound::Note(t) => (t.patch.level, ch.pan),
            Sound::Drum(h) => (1.3, (i32::from(h.drum.pan) + i32::from(ch.pan) - 64).clamp(0, 127) as u8),
        };
        let strength = self.velocity * loud(ch.volume) * loud(ch.expression) * level * HEADROOM;
        // Equal power; 0 and 1 both mean hard left, so 64 is exactly the middle.
        let angle = f32::from(pan.max(1) - 1) / 126.0 * FRAC_PI_2;
        let target = [strength * angle.cos(), strength * angle.sin()];
        let from = self.gain.unwrap_or(target);
        self.gain = Some(target);
        let per = [(target[0] - from[0]) / mix.len() as f32, (target[1] - from[1]) / mix.len() as f32];
        let mut gain = from;
        let mut add = |to: &mut [f32; 2], x: f32| {
            gain = [gain[0] + per[0], gain[1] + per[1]];
            to[0] += x * gain[0];
            to[1] += x * gain[1];
        };

        let (held, released, age, key) = (self.held, self.released(), self.age, self.key);
        self.age = self.age.saturating_add(mix.len() as u32);
        match &mut self.sound {
            Sound::Note(tone) => {
                let p = tone.patch;
                let mut semitone = f32::from(key) + ch.bend_semitones();
                let wheel = f32::from(ch.modulation) / 127.0 * 0.5;
                let depth = wheel + if held && age > VIBRATO_AFTER { p.vibrato } else { 0.0 };
                if depth > 0.0 {
                    semitone += depth * (TAU * VIBRATO_HZ * age as f32 / RATE).sin();
                }
                let pitch = hz(semitone);
                let steps = [wave::step(pitch), wave::step(pitch * p.second.0), wave::step(pitch * p.fm.0)];
                let first = wave::table(p.wave, pitch);
                let second = wave::table(p.wave, pitch * p.second.0);
                let sine = wave::table(Wave::Sine, pitch);
                // The modulator fades with the note, and high notes take less of it.
                let depth_now =
                    p.fm.1 * (0.35 + 0.65 * tone.env.max(f32::from(tone.attacking))) * (1000.0 / pitch.max(1000.0));
                let fm = depth_now * 4_294_967_296.0;
                let open = p.cutoff.0 + p.cutoff.1 * tone.bright * (0.4 + 0.6 * self.velocity);
                let filter = Coefficients::new(pitch * open, p.q);
                tone.bright *= fall(p.brightness).powi(mix.len() as i32);
                let (decay, release) = (fall(p.decay), fall(p.release));
                let attack = 1.0 / (p.attack * RATE).max(1.0);
                let norm = 1.0 / (1.0 + p.second.1 * 0.5);
                for to in mix.iter_mut() {
                    if released {
                        tone.attacking = false;
                        tone.env *= release;
                    } else if tone.attacking {
                        tone.env += attack;
                        if tone.env >= 1.0 {
                            tone.env = 1.0;
                            tone.attacking = false;
                        }
                    } else {
                        tone.env = p.sustain + (tone.env - p.sustain) * decay;
                    }
                    let bend = if fm > 0.0 { (wave::at(sine, tone.phase[2]) * fm) as i64 as u32 } else { 0 };
                    let mut x = wave::at(first, tone.phase[0].wrapping_add(bend));
                    if p.second.1 > 0.0 {
                        x += p.second.1 * wave::at(second, tone.phase[1]);
                    }
                    for (phase, step) in tone.phase.iter_mut().zip(steps) {
                        *phase = phase.wrapping_add(step);
                    }
                    let (low, _, _) = tone.filter.run(filter, x * norm);
                    add(to, low * tone.env);
                }
                tone.attacking || tone.env >= SILENT
            }
            Sound::Drum(hit) => {
                let d = hit.drum;
                let (band, noise_hz, noise_level, noise_time) = d.noise;
                let (start_hz, end_hz, tone_level, tone_time) = d.tone;
                let filter = Coefficients::new(noise_hz, 0.9);
                let sine = wave::table(Wave::Sine, start_hz);
                let choke = fall(0.02);
                let tone_fall = if tone_level > 0.0 { fall(tone_time) } else { 0.0 };
                let noise_fall = if noise_level > 0.0 { fall(noise_time) } else { 0.0 };
                let sweep = fall(0.08);
                for (i, to) in mix.iter_mut().enumerate() {
                    let at = age + i as u32;
                    // A clap is several hands, a hundredth of a second apart.
                    let clap = SAMPLE_RATE / 100;
                    if at > 0 && at.is_multiple_of(clap) && at / clap < u32::from(d.claps) {
                        hit.noise = 1.0;
                    }
                    let mut x = 0.0;
                    if tone_level > 0.0 {
                        x += wave::at(sine, hit.phase) * tone_level * hit.tone;
                        hit.phase = hit.phase.wrapping_add(wave::step(end_hz + (start_hz - end_hz) * hit.sweep));
                        hit.sweep *= sweep;
                    }
                    if noise_level > 0.0 {
                        hit.random ^= hit.random << 13;
                        hit.random ^= hit.random >> 17;
                        hit.random ^= hit.random << 5;
                        let white = hit.random as i32 as f32 * (1.0 / 2_147_483_648.0);
                        let (_, mid, high) = hit.filter.run(filter, white);
                        let shaped = match band {
                            Band::Above => high,
                            Band::Around => mid,
                        };
                        x += shaped * noise_level * hit.noise;
                    }
                    add(to, x);
                    hit.tone *= tone_fall;
                    hit.noise *= noise_fall;
                    if hit.choked {
                        hit.tone *= choke;
                        hit.noise *= choke;
                    }
                }
                let claps_left = age < u32::from(d.claps) * SAMPLE_RATE / 100;
                claps_left || hit.tone.max(hit.noise) >= SILENT
            }
        }
    }
}
