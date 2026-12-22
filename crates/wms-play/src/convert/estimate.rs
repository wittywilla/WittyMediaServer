// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Rough size and speed figures, shown as rough (LIB2-105). A sample encode (`Engine::sample`) measures the real ones for a
//! chosen file, and they're used in place of these once someone has run one.

use super::encoders::{encoder_codec, is_hardware};
use super::plan::{Action, Plan, StepKind, Verdict};
use super::source::{Source, VideoStream};

/// Seconds of the file a sample encode tries (LIB2-105): twenty, from the middle.
pub const SAMPLE_SECONDS: f64 = 20.0;

/// Fills a plan's `est_bytes` and `est_sec`.
pub fn estimate(src: &Source, pl: &mut Plan) {
    estimate_with(src, pl, std::thread::available_parallelism().map_or(1, |n| n.get()));
}

/// As [`estimate`], for a machine with this many cores.
pub fn estimate_with(src: &Source, pl: &mut Plan, cores: usize) {
    if matches!(pl.verdict, Verdict::Skip | Verdict::Refuse) || src.duration <= 0.0 {
        return;
    }
    // A file can claim to last for days: one stray subtitle will do it. Nothing with a picture runs at a tiny fraction of
    // an audio track's bitrate, so its size is a limit on its length.
    let mut duration = src.duration;
    if src.size > 0 {
        duration = duration.min(src.size as f64 / 2000.0);
    }
    let cores = cores.max(1) as f64;
    let (mut kbps_out, mut seconds) = (0.0_f64, 0.0_f64);
    for st in &pl.steps {
        if matches!(st.action, Action::Drop | Action::Leave) {
            continue;
        }
        match st.kind {
            StepKind::Video => {
                let Some(v) = src.video.iter().find(|v| v.index == st.index) else { continue };
                if st.encoder.is_empty() {
                    kbps_out += known_video_kbps(src, v) as f64;
                    continue;
                }
                let fps = v.fps.max(24.0);
                let (mut w, mut h) = (f64::from(v.width), f64::from(v.height));
                if h > 0.0 {
                    for f in &st.filters {
                        // The size all parts of a split film get.
                        if let Some((pw, ph)) = f
                            .strip_prefix("pad=")
                            .and_then(|r| r.split_once(':'))
                            .and_then(|(w, r)| Some((w.parse().ok()?, r.split(':').next()?.parse().ok()?)))
                        {
                            (w, h) = (pw, ph);
                        }
                        if let Some(rest) = f.strip_prefix("scale=-2:") {
                            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                            if let Ok(nh) = digits.parse::<f64>()
                                && nh > 0.0
                            {
                                (w, h) = (w * nh / h, nh);
                            }
                        }
                    }
                }
                let mut kbps = video_kbps_for(&st.encoder, w, h, quality_of(st));
                let known = known_video_kbps(src, v) as f64;
                if known > 0.0 {
                    kbps = kbps.min(known * 1.05); // an already small file doesn't grow much
                }
                kbps_out += kbps;
                seconds += duration * fps / encode_fps(&st.encoder, w * h, cores);
            }
            StepKind::Audio => {
                if st.encoder.is_empty() {
                    kbps_out += known_audio_kbps(src, st.index) as f64;
                } else {
                    kbps_out += rate_kbps(&st.bitrate) as f64;
                }
            }
            StepKind::Subtitle => kbps_out += 8.0,
            _ => {}
        }
    }
    pl.est_bytes = (kbps_out * 1000.0 / 8.0 * duration) as i64;
    if src.size > 0 {
        // Whatever the length says, a conversion doesn't come out several times bigger than it went in.
        pl.est_bytes = pl.est_bytes.min(src.size.saturating_mul(2));
    }
    // Copying takes as long as reading the file.
    pl.est_sec = seconds.max(src.size as f64 / (60.0 * 1024.0 * 1024.0));
}

/// What the file says, or what's left of its average after the sound.
fn known_video_kbps(src: &Source, v: &VideoStream) -> i64 {
    if v.kbps > 0 {
        return v.kbps;
    }
    if src.kbps <= 0 {
        return 0;
    }
    let sound: i64 = src.audio.iter().map(|a| known_audio_kbps(src, a.index)).sum();
    (src.kbps - sound).max(src.kbps / 5)
}

fn known_audio_kbps(src: &Source, index: u32) -> i64 {
    match src.audio.iter().find(|a| a.index == index) {
        Some(a) if a.kbps > 0 => a.kbps,
        Some(a) if a.lossless => 1800,
        Some(a) if a.channels > 2 => 640,
        _ => 192,
    }
}

/// "192k" as 192; 192 when it can't be read.
fn rate_kbps(s: &str) -> i64 {
    if s.len() < 2 {
        return 192;
    }
    s.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)
}

/// A film-like picture at quality 23 in H.264 is around 5 Mb/s at 1080p (LIB2-105); more detail takes less than its share
/// of extra data, and each 6 steps of quality doubles it. HEVC takes 0.6 of that, AV1 0.5, and a hardware encoder needs
/// 1.3 times as much.
pub fn video_kbps_for(encoder: &str, w: f64, h: f64, q: f64) -> f64 {
    let mut base = 5000.0 * ((w * h) / (1920.0 * 1080.0)).powf(0.75) * 2f64.powf((23.0 - q) / 6.0);
    match encoder_codec(encoder) {
        "hevc" => base *= 0.6,
        "av1" => base *= 0.5,
        _ => {}
    }
    if is_hardware(encoder) {
        base *= 1.3;
    }
    base
}

/// Reads the quality back from the options of a step, on the common scale.
fn quality_of(st: &super::plan::Step) -> f64 {
    let n = |s: &str| s.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<f64>().unwrap_or(0.0);
    for pair in st.args.chunks(2) {
        let [key, value] = pair else { continue };
        match key.as_str() {
            "-crf" => {
                return match st.encoder.as_str() {
                    "libx265" => n(value) - 4.0,
                    "libsvtav1" => n(value) - 8.0,
                    _ => n(value),
                };
            }
            "-cq" | "-global_quality" | "-qp" => return n(value) - 2.0,
            _ => {}
        }
    }
    23.0
}

/// Frames a second, roughly, per the machine's cores.
pub fn encode_fps(encoder: &str, pixels: f64, cores: f64) -> f64 {
    let scale = (1920.0 * 1080.0) / pixels.max(1.0);
    if is_hardware(encoder) {
        return 150.0 * scale;
    }
    let per_core = match encoder {
        "libx265" => 1.5,
        "libsvtav1" => 2.5,
        _ => 6.0,
    };
    (per_core * cores * 0.6 * scale).max(0.5)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::plan::{PlanOptions, decide};
    use super::super::policy::{PresetId, preset_policy};
    use super::super::source::tests::{audio, h264};
    use super::*;

    /// LIB2-105: the figures the row names.
    #[test]
    fn the_rule_of_thumb() {
        let at = |enc, w, h, q| video_kbps_for(enc, w, h, q);
        assert!((at("libx264", 1920.0, 1080.0, 23.0) - 5000.0).abs() < 1.0, "about 5000 kbps for 1080p at CRF 23");
        assert!((at("libx265", 1920.0, 1080.0, 23.0) - 3000.0).abs() < 1.0, "HEVC times 0.6");
        assert!((at("libsvtav1", 1920.0, 1080.0, 23.0) - 2500.0).abs() < 1.0, "AV1 times 0.5");
        assert!((at("h264_nvenc", 1920.0, 1080.0, 23.0) - 6500.0).abs() < 1.0, "hardware times 1.3");
        assert!((at("libx264", 1920.0, 1080.0, 17.0) - 10000.0).abs() < 1.0, "each 6 steps doubles it");
        assert!(at("libx264", 3840.0, 2160.0, 23.0) < 4.0 * 5000.0, "more detail takes less than its share");
        assert_eq!(SAMPLE_SECONDS, 20.0);
    }

    /// Port of TestEstimatesAreSensible.
    #[test]
    fn estimates_are_sensible() {
        let mut p = preset_policy(PresetId::SaveSpace).unwrap();
        let mut v = h264(1080);
        v.kbps = 20000;
        let mut a = audio(1, "ac3", 6, "en");
        a.default = true;
        let mut s = Source {
            duration: 7200.0,
            size: 20 << 30,
            kbps: 22000,
            video: vec![v],
            audio: vec![a],
            ..Source::default()
        };
        s.path = "/m/a.mkv".into();
        s.ext = "mkv".into();
        let env = super::super::plan::tests::test_env();
        let pl = decide(&s, &p, &env, PlanOptions::default());
        assert_eq!(pl.verdict, Verdict::Convert);
        assert!(
            pl.est_bytes > 0 && pl.est_bytes < s.size,
            "a bloated film should shrink: {} of {}",
            pl.est_bytes,
            s.size
        );
        assert!(pl.est_sec > 0.0, "no time");
        // An already tiny file isn't promised a saving.
        s.size = 1 << 28;
        s.kbps = 500;
        s.video[0].kbps = 300;
        s.audio[0].kbps = 128;
        p.video.skip_below_kbps = 0;
        let pl = decide(&s, &p, &env, PlanOptions::default());
        assert!(pl.est_bytes <= s.size * 2, "{}", pl.est_bytes);
        // Hardware is faster than software, HEVC slower than H.264.
        assert!(encode_fps("hevc_nvenc", 1920.0 * 1080.0, 4.0) > encode_fps("libx265", 1920.0 * 1080.0, 4.0));
        assert!(encode_fps("libx265", 1920.0 * 1080.0, 4.0) < encode_fps("libx264", 1920.0 * 1080.0, 4.0));
        // Skipped and refused plans have no estimate.
        let none = Source { duration: 60.0, ..Source::default() };
        let mut pl = Plan::refuse("no");
        estimate(&none, &mut pl);
        assert_eq!((pl.est_bytes, pl.est_sec), (0, 0.0));
    }

    #[test]
    fn a_false_length_is_held_to_the_size() {
        let mut v = h264(1080);
        v.kbps = 5000;
        let s = Source {
            path: "/m/a.mkv".into(),
            ext: "mkv".into(),
            duration: 86400.0 * 5.0,
            size: 10 << 20,
            video: vec![v],
            ..Source::default()
        };
        let mut v = s.video[0].clone();
        v.codec = "mpeg2video".into();
        let s = Source { video: vec![v], ..s };
        let p = preset_policy(PresetId::SaveSpace).unwrap();
        let env = super::super::plan::tests::test_env();
        let mut p = p;
        p.video.skip_below_kbps = 0;
        let pl = decide(&s, &p, &env, PlanOptions::default());
        // Five days of picture at megabits would be a hundred gigabytes; the size says otherwise.
        assert!(pl.est_bytes < 200 << 20, "{}", pl.est_bytes);
    }

    #[test]
    fn rates_read_back() {
        assert_eq!(rate_kbps("192k"), 192);
        assert_eq!(rate_kbps(""), 192);
        assert_eq!(rate_kbps("640k"), 640);
    }
}
