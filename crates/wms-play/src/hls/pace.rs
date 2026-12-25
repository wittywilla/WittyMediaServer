// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pacing of conversions to playback speed (LIB2-047 to 051).
//!
//! A player at 2x uses up what was made ahead twice as fast, so how far ahead FFmpeg keeps going, and how near the player
//! may come before a resting FFmpeg starts again, are counted in the player's time: both grow with its rate. The machine may
//! not keep up at all: a small NAS converting a 4K film is slower than real time even at 1x. Each job measures its own speed
//! (media seconds made per second), and a stream that falls behind the player while the player waits on it is restarted
//! once with a faster encoder setting. If that isn't enough either, [`Pace`] says so (`keeping_up` false, `fastest` true),
//! and the player steps down to a lower quality or tells the viewer, rather than stalling every few seconds.

use std::time::Duration;

use tokio::time::Instant;

use super::spec::Spec;

/// The slowest playback rate taken into account.
pub const MIN_RATE: f64 = 0.25;
/// The fastest.
pub const MAX_RATE: f64 = 16.0;
/// How long a job's speed is measured over.
pub const PACE_WINDOW: Duration = Duration::from_secs(20);
/// How long after it starts a job's speed isn't measured at all (FFmpeg's start, and the seek, are not its pace).
pub const PACE_SETTLE: Duration = Duration::from_secs(6);
/// A job keeps up when it makes at least this much more than the player uses. Exactly the player's rate leaves no room
/// for a moment's hiccup.
pub const KEEP_UP_MARGIN: f64 = 1.1;
/// The most lines-times-columns a second that Apple's chips are sure to convert as fast as they play: 4K at 30 pictures a
/// second is well inside it, at 60 not.
pub const APPLE_PIXELS: f64 = 400e6;
/// How long a stream that fell behind says what this machine can't do: it may only have been busy.
pub const REMEMBER_SLOW: Duration = Duration::from_secs(30 * 60);
/// The most pictures a second left when a stream keeps only some of its pictures.
const EASED_RATE: f64 = 31.0;

/// Every how many pictures one is kept, to ease a conversion of a source with this many a second. None when it has so few
/// that each counts.
pub fn keep_every(rate: (u32, u32)) -> Option<u32> {
    let every = (f64::from(rate.0) / f64::from(rate.1.max(1)) / EASED_RATE).ceil() as u32;
    (every > 1).then_some(every)
}

/// The piece length the counts below are meant for. Shorter pieces take more of them to cover the same time.
pub const COUNTED_PIECE_SEC: f64 = 4.0;

/// `count` pieces of [`COUNTED_PIECE_SEC`], as a number of pieces of `seg_sec`.
pub fn pieces(count: u32, seg_sec: f64) -> u32 {
    if seg_sec > 0.0 && seg_sec < COUNTED_PIECE_SEC {
        (f64::from(count) * COUNTED_PIECE_SEC / seg_sec).ceil() as u32
    } else {
        count
    }
}

/// FFmpeg stops when it is this many segments ahead of the viewer (LIB2-047).
pub const MAX_AHEAD_SEGS: u32 = 90;
/// ... and starts again as the viewer nears this many.
pub const WAKE_SEGS: u32 = 30;
/// Segments the viewer passed this many segments ago are removed.
pub const KEEP_BEHIND_SEGS: u32 = 150;
/// Pruning happens at most this often.
pub const PRUNE_EVERY: Duration = Duration::from_secs(30);

/// Clamps a rate a player said: out of range is clamped; 0, negative and not-a-number are ignored (paused).
pub fn clamp_rate(r: f64) -> Option<f64> {
    if r.is_nan() || r.is_infinite() || r <= 0.0 {
        return None;
    }
    Some(r.clamp(MIN_RATE, MAX_RATE))
}

/// How many segments ahead of the player a resting FFmpeg starts again: 30 of the player's seconds worth, whatever its
/// rate. Slower than 1x still keeps the 1x lead.
pub fn wake_ahead(rate: f64) -> u32 {
    (f64::from(WAKE_SEGS) * rate.max(1.0)).ceil() as u32
}

/// How far ahead FFmpeg goes before it rests: as much further than [`wake_ahead`] as at 1x, so a rest always has room
/// before the player comes near.
pub fn rest_ahead(rate: f64) -> u32 {
    wake_ahead(rate) + MAX_AHEAD_SEGS - WAKE_SEGS
}

/// One job's measured speed: samples of the newest finished segment over time.
#[derive(Debug, Clone)]
pub struct Meter {
    started: Instant,
    at: Vec<Instant>,
    seg: Vec<i64>,
    speed: f64,
}

impl Meter {
    /// A meter for a job that started at `started`.
    pub fn new(started: Instant) -> Meter {
        Meter { started, at: Vec::new(), seg: Vec::new(), speed: 0.0 }
    }

    /// Media seconds made per second over the window; 0 means not measured yet.
    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// Records that segments up to `last` are finished now, and works out the speed.
    pub fn note(&mut self, now: Instant, last: i64, seg_sec: f64) -> f64 {
        if now.saturating_duration_since(self.started) < PACE_SETTLE {
            return self.speed;
        }
        if self.seg.last() != Some(&last) {
            self.at.push(now);
            self.seg.push(last);
        }
        // Keep the window, plus the sample just before it, so a slow job that made one segment in the whole window still
        // has two points.
        while self.at.len() > 2 && now.saturating_duration_since(self.at[1]) > PACE_WINDOW {
            self.at.remove(0);
            self.seg.remove(0);
        }
        if self.at.len() < 2 {
            // Nothing finished since it settled. Once a window has gone by with nothing, it is slower than one segment per
            // window.
            if self.at.len() == 1 && now.saturating_duration_since(self.at[0]) > PACE_WINDOW {
                self.speed = seg_sec / now.saturating_duration_since(self.at[0]).as_secs_f64();
            }
            return self.speed;
        }
        // From the first sample to now: a job that has stopped making segments slows down as the wait for the next one
        // grows, not only when that one comes.
        let span = now.saturating_duration_since(self.at[0]).as_secs_f64();
        if span < PACE_SETTLE.as_secs_f64() {
            return self.speed;
        }
        self.speed = (self.seg[self.seg.len() - 1] - self.seg[0]) as f64 * seg_sec / span;
        self.speed
    }
}

/// How a stream's conversion is keeping up, for players and the log.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pace {
    /// How many seconds of the film the latest job makes per second; 0 means not measured yet.
    pub speed: f64,
    /// The player's playback rate as it last said.
    pub rate: f64,
    /// How far past the player's newest request the stream is made, in film seconds.
    pub lead_sec: f64,
    /// The conversion is at least as fast as the player, with a margin, or rests because it is far enough ahead. False only
    /// once measured.
    pub keeping_up: bool,
    /// The faster setting is already in use, so only a lower quality would help.
    pub fastest: bool,
    /// The converter runs, and hasn't made the first piece from where the player is.
    pub preparing: bool,
}

/// What the player sees of the pace: the speed against the rate, with the lead that excuses a slow job.
pub fn judge(speed: f64, rate: f64, lead_sec: f64, seg_sec: f64) -> bool {
    speed == 0.0
        || speed >= rate * KEEP_UP_MARGIN
        || lead_sec >= f64::from(wake_ahead(rate)) * seg_sec.max(COUNTED_PIECE_SEC)
}

/// The libx264 presets from slowest to fastest.
pub const X264_PRESETS: [&str; 10] =
    ["placebo", "veryslow", "slower", "slow", "medium", "fast", "faster", "veryfast", "superfast", "ultrafast"];

/// The libx264 preset `steps` faster than `p` (empty is `veryfast`, the default); one it doesn't know stays as it is
/// (LIB2-050).
pub fn faster_preset(p: &str, steps: usize) -> String {
    let p = if p.is_empty() { "veryfast" } else { p };
    match X264_PRESETS.iter().position(|x| *x == p) {
        Some(i) => X264_PRESETS[(i + steps).min(X264_PRESETS.len() - 1)].to_string(),
        None => p.to_string(),
    }
}

/// The most lines a conversion on the processor makes on a small machine.
pub const SOFTWARE_MAX_HEIGHT: u32 = 1080;
/// The most it makes of a picture taller than that (4K): decoding 4K HEVC 10-bit alone took 1.6 seconds a second of film at
/// 2 processors, so at 1080 lines even the fastest preset made only 0.9 times the film's speed, and at 720 lines 1.1 to 1.3.
pub const SMALL_FOUR_K_HEIGHT: u32 = 720;

/// The most lines a small machine's processor converts a picture of `height` lines to (LIB2-051).
pub fn small_software_height(height: u32) -> u32 {
    if height > SOFTWARE_MAX_HEIGHT + 8 { SMALL_FOUR_K_HEIGHT } else { SOFTWARE_MAX_HEIGHT }
}

/// Brings a conversion that the processor would do at more than 1080 lines down on a small machine (4K to 720 lines), and
/// says whether it did. A NAS with two cores converts 4K far slower than it plays, and the pictures of a 4K decoder and
/// encoder together outgrow a 1 GB container. A graphics chip that encodes is left to it (`hardware_encodes`).
pub fn cap_for_machine(spec: &mut Spec, small: bool, hardware_encodes: bool) -> bool {
    let height = spec.height.unwrap_or(0);
    let to = small_software_height(height);
    if spec.copy_video
        || spec.no_video
        || height <= SOFTWARE_MAX_HEIGHT + 8
        || spec.max_height.is_some_and(|m| m > 0 && m <= to)
        || !small
        || hardware_encodes
    {
        return false;
    }
    spec.max_height = Some(to);
    true
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn rates_are_clamped_and_leads_follow() {
        assert_eq!(clamp_rate(2.0), Some(2.0));
        assert_eq!(clamp_rate(400.0), Some(MAX_RATE));
        assert_eq!(clamp_rate(0.01), Some(MIN_RATE));
        assert_eq!(
            (clamp_rate(0.0), clamp_rate(-3.0), clamp_rate(f64::NAN), clamp_rate(f64::INFINITY)),
            (None, None, None, None)
        );
        // Port of TestLeadGrowsWithTheRate: counted in the player's time.
        assert_eq!((wake_ahead(1.0), rest_ahead(1.0)), (WAKE_SEGS, MAX_AHEAD_SEGS));
        assert_eq!(wake_ahead(2.0), 2 * WAKE_SEGS);
        assert_eq!(rest_ahead(2.0) - wake_ahead(2.0), MAX_AHEAD_SEGS - WAKE_SEGS);
        assert_eq!(wake_ahead(0.5), WAKE_SEGS, "slower keeps what 1x keeps");
        assert_eq!(wake_ahead(3.0), 3 * WAKE_SEGS);
    }

    /// Port of TestPaceMeasuresSpeed: film seconds made per second, over the last window, from once FFmpeg has settled.
    #[tokio::test(start_paused = true)]
    async fn the_meter_measures_speed() {
        let t0 = Instant::now();
        let mut m = Meter::new(t0);
        assert_eq!(m.note(t0 + Duration::from_secs(2), 3, 4.0), 0.0, "before it settled");
        // From settling on, one segment of 4 s every 5 s: 0.8x.
        let mut last = 3;
        let mut got = 0.0;
        let mut at = PACE_SETTLE;
        while at <= PACE_SETTLE + Duration::from_secs(30) {
            if (at - PACE_SETTLE).as_millis().is_multiple_of(5000) {
                last += 1;
            }
            got = m.note(t0 + at, last, 4.0);
            at += Duration::from_millis(250);
        }
        assert!((0.7..=0.9).contains(&got), "one 4 s segment every 5 s: {got}");
        // Nothing at all for a whole window: slower than one segment a window.
        let mut q = Meter::new(t0);
        q.note(t0 + PACE_SETTLE, 0, 4.0);
        let got = q.note(t0 + PACE_SETTLE + PACE_WINDOW + Duration::from_secs(1), 0, 4.0);
        assert!(got > 0.0 && got <= 4.0 / PACE_WINDOW.as_secs_f64(), "stuck: {got}");
    }

    #[test]
    fn judging_the_pace() {
        assert!(judge(0.0, 2.0, 0.0, 4.0), "not measured yet");
        assert!(judge(2.3, 2.0, 0.0, 4.0));
        assert!(!judge(0.6, 2.0, 12.0, 4.0));
        assert!(judge(0.6, 2.0, 240.0, 4.0), "far enough ahead");
    }

    /// Port of TestFasterPreset.
    #[test]
    fn faster_presets() {
        for (p, want) in [
            ("", "ultrafast"),
            ("veryfast", "ultrafast"),
            ("medium", "faster"),
            ("superfast", "ultrafast"),
            ("ultrafast", "ultrafast"),
            ("odd", "odd"),
        ] {
            assert_eq!(faster_preset(p, 2), want, "{p:?}");
        }
        assert_eq!(faster_preset("veryfast", 1), "superfast");
    }

    fn spec(height: u32) -> Spec {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.mkv");
        let _ = std::fs::write(&p, b"x");
        let input = super::super::spec::Input::file(wms_guard::check(&p, None).unwrap());
        let mut s = Spec::new("v-a", input, 60.0);
        s.height = Some(height);
        s
    }

    #[test]
    fn shorter_pieces_cover_the_same_time() {
        assert_eq!((pieces(90, 4.0), pieces(90, 2.0), pieces(6, 2.0)), (90, 180, 12));
        assert_eq!(pieces(30, 10.0), 30, "longer pieces are counted as they were");
        assert!(judge(0.6, 1.0, 120.0, 2.0) && !judge(0.6, 1.0, 118.0, 2.0));
    }

    /// Port of TestSmallMachineConvertsTo1080.
    #[test]
    fn a_small_machine_caps_4k() {
        let mut s = spec(2160);
        assert!(cap_for_machine(&mut s, true, false) && s.max_height == Some(720), "4K on a small machine");
        let mut s = spec(2160);
        s.max_height = Some(1080);
        assert!(
            cap_for_machine(&mut s, true, false) && s.max_height == Some(720),
            "4K asked at 1080p on a small machine"
        );
        let mut copy = spec(2160);
        copy.copy_video = true;
        let mut wide = spec(1600);
        wide.max_height = Some(720);
        let mut none = spec(2160);
        none.no_video = true;
        for (name, mut s) in [("copy", copy), ("1080p", spec(1080)), ("wide 4K", wide), ("no video", none)] {
            assert!(!cap_for_machine(&mut s, true, false), "{name}: capped");
        }
        let mut roomy = spec(2160);
        assert!(!cap_for_machine(&mut roomy, false, false) && roomy.max_height.is_none(), "a roomy machine keeps 4K");
        let mut chip = spec(2160);
        assert!(!cap_for_machine(&mut chip, true, true), "a chip that encodes is left to it");
        assert_eq!(
            (small_software_height(2160), small_software_height(1088), small_software_height(1090)),
            (720, 1080, 720)
        );
    }

    /// LIB2-047, LIB2-049 and LIB2-050: the numbers the keep-ahead and pacing rules are made of.
    #[test]
    fn keep_ahead_and_pacing_numbers() {
        assert_eq!((MAX_AHEAD_SEGS, WAKE_SEGS, KEEP_BEHIND_SEGS), (90, 30, 150));
        assert_eq!(
            (PRUNE_EVERY, PACE_WINDOW, PACE_SETTLE),
            (Duration::from_secs(30), Duration::from_secs(20), Duration::from_secs(6))
        );
        assert!((KEEP_UP_MARGIN - 1.1).abs() < f64::EPSILON);
        let kept = [(24, 1), (30, 1), (48, 1), (60000, 1001), (120, 1)].map(keep_every);
        assert_eq!(kept, [None, None, Some(2), Some(2), Some(4)]);
        assert!((MIN_RATE - 0.25).abs() < f64::EPSILON && (MAX_RATE - 16.0).abs() < f64::EPSILON);
    }
}
