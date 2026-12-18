// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Checking a new file before anything is done with the old one (LIB2-106). The questions: can it be opened, are the
//! tracks there that the plan says, is it as long as the old one, and does it really decode? A wrong answer to any of them
//! throws the new file away.

use std::path::Path;
use std::time::Duration;

use wms_media::{RunOptions, Tools, file_input, proc};

use super::Error;
use super::plan::{Action, Plan, StepKind};
use super::source::Source;

/// How many streams the plan says the new file holds: (picture, sound, subtitles).
pub fn expected(pl: &Plan) -> (usize, usize, usize) {
    let (mut v, mut a, mut s) = (0, 0, 0);
    for st in &pl.steps {
        match st.action {
            Action::Keep | Action::Convert | Action::Add => match st.kind {
                StepKind::Video => v += 1,
                StepKind::Audio => a += 1,
                StepKind::Subtitle => s += 1,
                _ => {}
            },
            Action::Embed => s += 1,
            _ => {}
        }
    }
    (v, a, s)
}

/// Allows what muxing and rounding move: two seconds, or one percent of a long film.
pub fn length_ok(before: f64, after: f64) -> bool {
    if before <= 0.0 {
        return after > 0.0;
    }
    (before - after).abs() <= f64::max(2.0, before * 0.01)
}

/// A length as `h:mm:ss`.
pub fn clock(sec: f64) -> String {
    let n = sec.max(0.0) as u64;
    format!("{}:{:02}:{:02}", n / 3600, n / 60 % 60, n % 60)
}

fn problem(why: impl Into<String>) -> Error {
    Error::Verify(why.into())
}

/// Checks a new file against its source and plan: the probe opens it, the stream counts match, sound is there when the
/// old file had it, covers and chapters are kept, the length is within the larger of 2 seconds and 1 percent, and three
/// seconds decode at the start, the middle and the end. Dropping the future stops the work.
///
/// # Errors
/// [`Error::Verify`] with a sentence for a person; the old file stays.
pub async fn verify(tools: &Tools, src: &Source, pl: &Plan, path: &Path) -> Result<(), Error> {
    let info = match tokio::time::timeout(Duration::from_secs(120), tools.probe(path)).await {
        Ok(Ok(i)) => i,
        _ => return Err(problem("The new file couldn't be opened, so the old one stays.")),
    };
    let out = Source::inspect(path, &info);
    let (want_v, want_a, want_s) = expected(pl);
    if out.video.len() != want_v {
        return Err(problem(format!(
            "The new file has {} picture streams and should have {want_v}, so the old one stays.",
            out.video.len()
        )));
    }
    if out.audio.len() != want_a {
        return Err(problem(format!(
            "The new file has {} sound tracks and should have {want_a}, so the old one stays.",
            out.audio.len()
        )));
    }
    if out.subs.len() != want_s {
        return Err(problem(format!(
            "The new file has {} subtitle tracks and should have {want_s}, so the old one stays.",
            out.subs.len()
        )));
    }
    if !src.audio.is_empty() && out.audio.is_empty() {
        return Err(problem("The new file has no sound and the old one has, so the old one stays."));
    }
    let want_covers = pl.steps.iter().filter(|s| s.kind == StepKind::Cover && s.action == Action::Keep).count();
    if out.covers.len() < want_covers {
        return Err(problem("The new file lost its cover picture, so the old one stays."));
    }
    if src.chapters > 0 && out.chapters == 0 {
        return Err(problem("The new file lost its chapters, so the old one stays."));
    }
    if !length_ok(src.duration, out.duration) {
        // A file with broken times can say the wrong length. What's really in it decides.
        let real = match tokio::time::timeout(Duration::from_secs(600), tools.measure_duration_seconds(&src.path)).await
        {
            Ok(Some(s)) => s,
            _ => 0.0,
        };
        if real <= 0.0 || !length_ok(real, out.duration) {
            return Err(problem(format!(
                "The new file is {} long and the old one is {}, so the old one stays.",
                clock(out.duration),
                clock(src.duration)
            )));
        }
    }
    decodes(tools, path, out.duration, !out.audio.is_empty()).await
}

/// Plays a few seconds from the start, middle and end, really decoding them.
async fn decodes(tools: &Tools, path: &Path, length: f64, has_audio: bool) -> Result<(), Error> {
    let checked = wms_guard::check(path, None).map_err(|r| problem(r.message()))?;
    let mut points = vec![0.0];
    if length > 12.0 {
        points.push(length / 2.0);
        points.push((length - 6.0).max(0.0));
    }
    for at in points {
        let mut args = proc::args([
            "-hide_banner",
            "-nostdin",
            "-loglevel",
            "error",
            "-xerror",
            "-threads",
            "2",
            "-ss",
            &format!("{at:.3}"),
        ]);
        args.extend(file_input(checked.as_path()));
        args.extend(proc::args(["-t", "3", "-map", "0:v:0"]));
        if has_audio {
            args.extend(proc::args(["-map", "0:a:0"]));
        }
        args.extend(proc::args(["-f", "null", "-"]));
        let opts = RunOptions { timeout: Some(Duration::from_secs(300)), low_priority: true, ..RunOptions::default() };
        match proc::run(&tools.ffmpeg, &args, &opts).await {
            Ok(o) if o.success() => {}
            _ => return Err(problem(format!("The new file wouldn't play from {}, so the old one stays.", clock(at)))),
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::plan::{PlanOptions, decide, tests::test_env};
    use super::super::policy::{PresetId, preset_policy};
    use super::super::source::tests::{audio, h264};
    use super::*;

    /// Port of TestLengthOK.
    #[test]
    fn length_ok_allows_what_muxing_moves() {
        for (a, b, ok) in [
            (100.0, 100.0, true),
            (100.0, 101.5, true),
            (100.0, 103.0, false),
            (7200.0, 7260.0, true),
            (7200.0, 7400.0, false),
            (0.0, 5.0, true),
            (0.0, 0.0, false),
        ] {
            assert_eq!(length_ok(a, b), ok, "{a} {b}");
        }
        assert_eq!(clock(3725.0), "1:02:05");
        assert_eq!(clock(-4.0), "0:00:00");
    }

    #[test]
    fn expected_counts() {
        let mut a = audio(1, "ac3", 6, "en");
        a.default = true;
        let s = super::super::plan::tests::src("a.mkv", 60.0, vec![h264(1080)], vec![a]);
        let pl = decide(&s, &preset_policy(PresetId::Compatible).unwrap(), &test_env(), PlanOptions::default());
        // The added stereo track is counted beside the kept surround one.
        assert_eq!(expected(&pl), (1, 2, 0));
    }
}
