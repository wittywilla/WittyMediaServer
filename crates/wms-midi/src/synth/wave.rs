// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Wave tables, built from their overtones once. Each wave is kept with fewer and fewer of them,
//! so a high note can be played from a table that holds nothing above what the sample rate can.

use std::f32::consts::TAU;
use std::sync::OnceLock;

use crate::SAMPLE_RATE;

const BITS: u32 = 11;
const SIZE: usize = 1 << BITS;
/// Overtones in the richest table; each level after has half.
const RICHEST: usize = 128;
const LEVELS: usize = 8;
const WAVES: usize = 7;

#[derive(Debug, Clone, Copy)]
pub(super) enum Wave {
    Sine,
    Triangle,
    Saw,
    Square,
    /// A quarter-width pulse: thin and nasal.
    Pulse,
    /// Drawbars.
    Organ,
    /// Struck string: falls away faster than a saw.
    String,
}

/// The strength of overtone `n` (from 1) of a wave.
fn overtone(wave: usize, n: usize) -> f32 {
    let k = n as f32;
    let odd = n % 2 == 1;
    match wave {
        0 => f32::from(n == 1),
        1 if odd => (if n % 4 == 1 { 1.0 } else { -1.0 }) / (k * k),
        2 => 1.0 / k,
        3 if odd => 1.0 / k,
        4 => (std::f32::consts::PI * k * 0.25).sin() / k,
        5 => match n {
            1 => 1.0,
            2 => 0.8,
            3 => 0.55,
            4 => 0.4,
            6 => 0.2,
            8 => 0.25,
            _ => 0.0,
        },
        6 => 1.0 / (k * k.sqrt()),
        _ => 0.0,
    }
}

type Table = [f32; SIZE + 1];

fn tables() -> &'static [Table] {
    static TABLES: OnceLock<Vec<Table>> = OnceLock::new();
    TABLES.get_or_init(|| {
        let sine: Vec<f32> = (0..SIZE).map(|i| (TAU * i as f32 / SIZE as f32).sin()).collect();
        let mut all = vec![[0f32; SIZE + 1]; WAVES * LEVELS];
        for (index, table) in all.iter_mut().enumerate() {
            let (wave, level) = (index / LEVELS, index % LEVELS);
            for n in 1..=(RICHEST >> level) {
                let a = overtone(wave, n);
                if a != 0.0 {
                    for (i, s) in table[..SIZE].iter_mut().enumerate() {
                        *s += a * sine[(i * n) % SIZE];
                    }
                }
            }
            let peak = table.iter().fold(0f32, |m, s| m.max(s.abs()));
            if peak > 0.0 {
                table.iter_mut().for_each(|s| *s /= peak);
            }
            table[SIZE] = table[0];
        }
        all
    })
}

/// The table to play `wave` from at `hz`.
pub(super) fn table(wave: Wave, hz: f32) -> &'static Table {
    let fits = (SAMPLE_RATE as f32 * 0.45 / hz.max(1.0)) as usize;
    let level = (0..LEVELS - 1).find(|&l| (RICHEST >> l) <= fits).unwrap_or(LEVELS - 1);
    &tables()[wave as usize * LEVELS + level]
}

/// How far a 32-bit phase moves each frame at `hz`.
pub(super) fn step(hz: f32) -> u32 {
    (f64::from(hz) * (f64::from(u32::MAX) + 1.0) / f64::from(SAMPLE_RATE)) as u32
}

/// The table's value at a phase, a whole turn being the whole of `u32`.
#[inline]
pub(super) fn at(table: &Table, phase: u32) -> f32 {
    let i = (phase >> (32 - BITS)) as usize;
    let frac = (phase << BITS) as f32 * (1.0 / 4_294_967_296.0);
    let a = table[i];
    a + (table[i + 1] - a) * frac
}
