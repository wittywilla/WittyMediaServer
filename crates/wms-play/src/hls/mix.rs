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
}

impl SecondPicture {
    /// The graph that lays input `n` over the picture labelled `under`. It ends in its overlay, for the caller to go
    /// on from or to name.
    pub fn graph(&self, under: &str, n: usize, from: f64) -> String {
        format!(
            "[{under}]split[base][ref];[{n}:v:0]setpts=PTS-STARTPTS+{:.3}/TB[p0];\
             [p0][ref]scale=w=trunc(rw*{:.4}/2)*2:h=-2[pip];\
             [base][pip]overlay=x=W*{:.4}:y=H*{:.4}:eof_action=pass:repeatlast=0",
            self.timed.delay(from),
            self.width,
            self.x,
            self.y
        )
    }
}
