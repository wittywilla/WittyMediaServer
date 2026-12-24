// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A second sound mixed into the first, such as a commentary, and a second picture shown over it.

use super::spec::Input;

/// What is laid over the first stream.
#[derive(Debug, Clone, Default)]
pub struct Second {
    /// A sound mixed into the first.
    pub sound: Option<SecondSound>,
    /// A picture over the first.
    pub picture: Option<SecondPicture>,
}

/// When a second stream is heard or seen.
#[derive(Debug, Clone)]
pub struct Timed {
    /// The stream.
    pub input: Input,
    /// Seconds into it that are its beginning here.
    pub skip: f64,
    /// Seconds into the first at which it begins.
    pub at: f64,
}

impl Timed {
    /// The options that open it for a run that starts `from` seconds into the first.
    pub fn args(&self, from: f64) -> Vec<std::ffi::OsString> {
        let seek = self.skip + (from - self.at).max(0.0);
        let mut args: Vec<std::ffi::OsString> = Vec::new();
        if seek > 0.0 {
            args.extend(["-ss".into(), format!("{seek:.3}").into()]);
        }
        args.extend(self.input.args());
        args
    }

    /// How long into such a run it begins.
    fn delay(&self, from: f64) -> f64 {
        (self.at - from).max(0.0)
    }
}

/// A sound mixed into the first.
#[derive(Debug, Clone)]
pub struct SecondSound {
    /// What it is read from, and when it is heard.
    pub timed: Timed,
    /// Decibels louder; negative is quieter.
    pub gain: f64,
}

impl SecondSound {
    /// The graph that mixes input `n` into `first`, after `filters` on the first. Its result is `[aout]`.
    pub fn graph(&self, first: &str, n: usize, from: f64, filters: &str) -> String {
        format!(
            "[{first}]{filters}[a0];[{n}:a:0]volume={:.2}dB,adelay={:.0}:all=1[a1];\
             [a0][a1]amix=inputs=2:duration=first:dropout_transition=0:normalize=0[aout]",
            self.gain,
            self.timed.delay(from) * 1000.0
        )
    }
}

/// A picture over the first: where its corner is and how wide it is, as shares of the first.
#[derive(Debug, Clone)]
pub struct SecondPicture {
    /// What it is read from, and when it is seen.
    pub timed: Timed,
    /// Its left edge.
    pub x: f64,
    /// Its top edge.
    pub y: f64,
    /// Its width.
    pub width: f64,
    /// Where it goes later on, in the order of when.
    pub moves: Vec<Move>,
    /// How much of the first shows through it: 0 none, 255 all.
    pub see_through: u8,
}

/// A change of a second picture's place and size.
#[derive(Debug, Clone, Copy)]
pub struct Move {
    /// Seconds into the first.
    pub at: f64,
    /// Its left edge from then on.
    pub x: f64,
    /// Its top edge from then on.
    pub y: f64,
    /// Its width from then on.
    pub width: f64,
}

impl SecondPicture {
    /// The graph that lays input `n` over the picture labelled `under`. It ends in its overlay, for the caller to go
    /// on from or to name.
    pub fn graph(&self, under: &str, n: usize, from: f64) -> String {
        // Where it is when the run starts, and what changes while it runs.
        let mut now = (self.x, self.y, self.width);
        let mut later = Vec::new();
        for m in &self.moves {
            if m.at <= from {
                now = (m.x, m.y, m.width);
            } else {
                later.push(*m);
            }
        }
        let value = |first: f64, of: fn(&Move) -> f64| {
            let changes = later.iter().fold(format!("{first:.4}"), |before, m| {
                format!("if(gte(t,{:.3}),{:.4},{before})", m.at - from, of(m))
            });
            if later.is_empty() { changes } else { format!("({changes})") }
        };
        let (x, y, width) = (value(now.0, |m| m.x), value(now.1, |m| m.y), value(now.2, |m| m.width));
        let (width, x, y, eval) = if later.is_empty() {
            (format!("trunc(rw*{width}/2)*2"), format!("W*{x}"), format!("H*{y}"), "")
        } else {
            (format!("'trunc(rw*{width}/2)*2'"), format!("'W*{x}'"), format!("'H*{y}'"), ":eval=frame")
        };
        let through = match self.see_through {
            0 => String::new(),
            n => format!(",format=yuva420p,colorchannelmixer=aa={:.3}", 1.0 - f64::from(n) / 255.0),
        };
        format!(
            "[{under}]split[base][ref];[{n}:v:0]setpts=PTS-STARTPTS+{:.3}/TB{through}[p0];\
             [p0][ref]scale=w={width}:h=-2{eval}[pip];[base][pip]overlay=x={x}:y={y}:eof_action=pass:repeatlast=0",
            self.timed.delay(from),
        )
    }
}
