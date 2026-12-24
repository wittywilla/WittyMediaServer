// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A canvas made from a title's own video: a few seconds cut from it, silent, small, and joined end to start so it loops
//! without a jump. It plays behind a page's text, so it is small everywhere, and smaller where FFmpeg has less to work
//! with. The cut is made once and kept; the encoder is whatever H.264 this FFmpeg has, a graphics chip's when it has
//! one and the processor's otherwise.

use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use wms_media::Tools;
use wms_media::proc::{self, Child, RunOptions};

/// How much of the end is blended into the start.
pub const FADE_MS: u64 = 1000;
/// The longest canvas that can be asked for.
pub const MAX_MS: u64 = 15_000;
/// The shortest.
pub const MIN_MS: u64 = 2_000;
/// The biggest a made canvas may come out.
pub const MAX_BYTES: u64 = 30 << 20;

/// How much a machine has to give.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Machine {
    /// Very little.
    Tiny,
    /// Not much.
    Small,
    /// Plenty.
    Roomy,
}

/// How big a canvas is on a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    /// The tallest it is, in pixels.
    pub height: u32,
    /// Frames each second.
    pub fps: u32,
    /// How long it is when nothing else is asked, in milliseconds.
    pub duration_ms: u64,
}

/// What a machine makes.
pub fn shape(machine: Machine) -> Shape {
    match machine {
        Machine::Tiny => Shape { height: 360, fps: 15, duration_ms: 5_000 },
        Machine::Small => Shape { height: 480, fps: 24, duration_ms: 6_000 },
        Machine::Roomy => Shape { height: 720, fps: 24, duration_ms: 8_000 },
    }
}

/// The H.264 encoders that can be used, best first: a graphics chip's when there is one (it frees the processor), then
/// the ones that need no chip. Each takes frames from memory as they are.
const ENCODERS: [&str; 7] =
    ["h264_nvenc", "h264_qsv", "h264_videotoolbox", "h264_amf", "h264_mf", "libx264", "libopenh264"];

/// The H.264 encoders this FFmpeg has, best first. One may be there without the chip it needs, so a canvas is tried with
/// each in turn until one makes it.
pub fn encoders(tools: &Tools) -> Vec<&'static str> {
    ENCODERS.into_iter().filter(|e| tools.has_encoder(e)).collect()
}

/// What is cut.
#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    /// Where in the video it starts.
    pub start_ms: u64,
    /// How long the canvas is.
    pub duration_ms: u64,
    /// How much of the end is blended into the start, in milliseconds; 0 blends nothing.
    pub fade_ms: u64,
    /// Black bars baked into the video, cut away first (FFmpeg's `crop=w:h:x:y`).
    pub crop: Option<String>,
}

impl Cut {
    /// How much of the video the cut takes.
    pub fn needs_ms(&self) -> u64 {
        self.duration_ms + self.fade_ms
    }
}

impl Cut {
    /// The whole of a part that was chosen to loop, from a clip of its own: its end is blended into its start, so the
    /// canvas is that much shorter than the part.
    pub fn looped(start_ms: u64, part_ms: u64) -> Cut {
        let fade_ms = FADE_MS.min(part_ms / 4);
        Cut { start_ms, duration_ms: part_ms - fade_ms, fade_ms, crop: None }
    }
}

fn secs(ms: u64) -> String {
    format!("{:.3}", ms as f64 / 1000.0)
}

/// The arguments that make the canvas at `out` from the video at `input`.
pub fn args(shape: Shape, cut: &Cut, encoder: &str, input: &Path, out: &Path) -> Vec<OsString> {
    let mut a =
        proc::args(["-v", "error", "-nostdin", "-y", "-progress", "pipe:1", "-stats_period", "0.1", "-nostats", "-ss"]);
    a.push(secs(cut.start_ms).into());
    a.extend(proc::args(["-t"]));
    a.push(secs(cut.needs_ms() + 1000).into());
    a.extend(wms_media::formats::file_input(input));
    // An even height, as the picture's format needs.
    let scale = format!(
        "scale=-2:'trunc(min({},ih)/2)*2':flags=bilinear,fps={},format=yuv420p",
        shape.height, shape.fps
    );
    let scale = match &cut.crop {
        Some(crop) => format!("{crop},{scale}"),
        None => scale,
    };
    a.extend(proc::args(["-an", "-sn", "-dn", "-map_metadata", "-1", "-map_chapters", "-1"]));
    if cut.fade_ms > 0 {
        let f = secs(cut.fade_ms);
        let filter = format!(
            "[0:v:0]{scale},split=2[main][head];[head]trim=0:{f},setpts=PTS-STARTPTS[h];\
             [main]trim={f}:{},setpts=PTS-STARTPTS[m];\
             [m][h]xfade=transition=fade:duration={f}:offset={},format=yuv420p[out]",
            secs(cut.duration_ms + cut.fade_ms),
            secs(cut.duration_ms - cut.fade_ms),
        );
        a.extend(proc::args([
            "-filter_complex",
            filter.as_str(),
            "-map",
            "[out]",
            "-t",
            secs(cut.duration_ms).as_str(),
        ]));
    } else {
        a.extend(proc::args(["-map", "0:v:0", "-vf", scale.as_str(), "-t", secs(cut.duration_ms).as_str()]));
    }
    a.extend(proc::args(["-c:v", encoder]));
    if encoder == "libx264" {
        a.extend(proc::args(["-preset", "veryfast", "-crf", "28", "-profile:v", "main"]));
    } else {
        a.extend(proc::args(["-b:v", "900k"]));
    }
    a.extend(proc::args(["-pix_fmt", "yuv420p", "-threads", "1", "-movflags", "+faststart", "-f", "mp4"]));
    a.push(out.as_os_str().to_owned());
    a
}

/// Why a canvas wasn't made.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// It was asked to stop.
    #[error("it was cancelled")]
    Cancelled,
    /// FFmpeg couldn't.
    #[error("FFmpeg couldn't make it: {0}")]
    Failed(String),
    /// It came out too big to keep.
    #[error("the canvas came out at {} MB, over the {} MB limit; ask for a shorter one", .0 >> 20, MAX_BYTES >> 20)]
    TooBig(u64),
}

/// Makes the canvas. `told` is given how far it is (0 to 100) now and then and answers whether to go on; the
/// processor's priority is lowered, as this is background work.
pub async fn make(
    tools: &Tools,
    shape: Shape,
    cut: &Cut,
    encoder: &str,
    input: &Path,
    out: &Path,
    mut told: impl FnMut(u8) -> bool,
) -> Result<(), Error> {
    let args = args(shape, cut, encoder, input, out);
    let mut child = Child::spawn(&tools.ffmpeg, &args, true, Stdio::piped(), Stdio::piped())
        .map_err(|e| Error::Failed(e.to_string()))?;
    let stdout = child.inner_mut().stdout.take();
    let stderr = child.inner_mut().stderr.take();
    let (send, mut receive) = tokio::sync::watch::channel(0u64);
    let reader = stdout.map(|so| {
        tokio::spawn(async move {
            let mut lines = BufReader::new(so).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(v) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<u64>().ok()) {
                    let _ = send.send(v);
                }
            }
        })
    });
    let errors = stderr.map(|mut se| {
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            let mut text = Vec::new();
            let _ = se.read_to_end(&mut text).await;
            let text = String::from_utf8_lossy(&text).into_owned();
            text.chars().rev().take(600).collect::<Vec<_>>().into_iter().rev().collect::<String>()
        })
    });
    let total_us = (cut.duration_ms * 1000).max(1);
    let status = loop {
        match tokio::time::timeout(Duration::from_millis(100), child.wait()).await {
            Ok(status) => break status.map_err(|e| Error::Failed(e.to_string()))?,
            Err(_) => {
                let done = *receive.borrow_and_update();
                let percent = u8::try_from((done * 100 / total_us).min(99)).unwrap_or(99);
                if !told(percent) {
                    let _ = child.kill().await;
                    let _ = tokio::fs::remove_file(out).await;
                    return Err(Error::Cancelled);
                }
            }
        }
    };
    if let Some(r) = reader {
        let _ = r.await;
    }
    let tail = match errors {
        Some(e) => e.await.unwrap_or_default(),
        None => String::new(),
    };
    if !status.success() {
        return Err(Error::Failed(tail.trim().to_owned()));
    }
    let size = tokio::fs::metadata(out).await.map(|m| m.len()).unwrap_or(0);
    if size == 0 {
        return Err(Error::Failed("FFmpeg made nothing".into()));
    }
    if size > MAX_BYTES {
        return Err(Error::TooBig(size));
    }
    told(100);
    Ok(())
}

/// Finds black bars baked into a video, from two seconds of it at `start_ms`, as a crop for FFmpeg; None when there are
/// none worth cutting (under 8 pixels a side) or it couldn't tell. A canvas fills a page's cover or the screen, where
/// bars would show.
pub async fn letterbox(tools: &Tools, input: &Path, start_ms: u64) -> Option<String> {
    let mut args = proc::args(["-v", "info", "-nostdin", "-ss"]);
    args.push(secs(start_ms).into());
    args.extend(proc::args(["-t", "2"]));
    args.extend(wms_media::formats::file_input(input));
    args.extend(proc::args(["-an", "-sn", "-dn", "-vf", "cropdetect=limit=24:round=2:reset=0", "-f", "null", "-"]));
    let opts = RunOptions {
        timeout: Some(Duration::from_secs(30)),
        stderr_head: 0,
        stderr_end: 64 << 10,
        ..RunOptions::default()
    };
    let out = proc::run(&tools.ffmpeg, &args, &opts).await.ok()?;
    crop_from(&out.stderr)
}

/// The last crop FFmpeg's cropdetect said, unless it is under 8 pixels a side.
fn crop_from(text: &str) -> Option<String> {
    let last = text.lines().rev().find_map(|l| {
        let rest = &l[l.find("crop=")? + 5..];
        let nums: Vec<u32> = rest.split(|c: char| !c.is_ascii_digit()).take(4).filter_map(|n| n.parse().ok()).collect();
        (nums.len() == 4).then_some(nums)
    })?;
    (last[2] >= 8 || last[3] >= 8).then(|| format!("crop={}:{}:{}:{}", last[0], last[1], last[2], last[3]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smaller_machine_makes_a_smaller_canvas() {
        let (t, s, r) = (shape(Machine::Tiny), shape(Machine::Small), shape(Machine::Roomy));
        assert!(t.height < s.height && s.height < r.height);
        assert!(t.fps <= s.fps && t.duration_ms < r.duration_ms);
    }

    #[test]
    fn the_blend_takes_a_second_more_of_the_video() {
        let cut = Cut { start_ms: 0, duration_ms: 6000, fade_ms: FADE_MS, crop: None };
        assert_eq!(cut.needs_ms(), 7000);
        assert_eq!(Cut { fade_ms: 0, ..cut }.needs_ms(), 6000);
    }

    #[test]
    fn the_arguments_cut_silent_loop_and_fade() {
        let cut = Cut { start_ms: 12_500, duration_ms: 6000, fade_ms: FADE_MS, crop: Some("crop=640:272:0:44".into()) };
        let a: Vec<String> = args(shape(Machine::Small), &cut, "libx264", Path::new("in.mkv"), Path::new("out.mp4"))
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let line = a.join(" ");
        assert!(line.contains("-an") && line.contains("-sn") && line.contains("-map_metadata -1"), "{line}");
        assert!(line.contains("-ss 12.500"), "{line}");
        assert!(line.contains("xfade=transition=fade:duration=1.000:offset=5.000"), "{line}");
        assert!(line.contains("crop=640:272:0:44,scale=-2:'trunc(min(480,ih)/2)*2'"), "{line}");
        assert!(line.contains("-t 6.000") && line.contains("-crf 28"), "{line}");
        let plain = Cut { fade_ms: 0, crop: None, ..cut };
        let line = args(shape(Machine::Tiny), &plain, "h264_nvenc", Path::new("in.mkv"), Path::new("out.mp4"))
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(!line.contains("xfade") && line.contains("-b:v 900k") && line.contains("fps=15"), "{line}");
    }

    #[test]
    fn the_ready_copy_of_a_clip_is_one_small_silent_loop() {
        // A chosen part of 4 seconds: a second of it is the blend.
        let cut = Cut::looped(2_000, 4_000);
        assert_eq!((cut.duration_ms, cut.fade_ms, cut.needs_ms()), (3_000, 1_000, 4_000));
        // A short part blends a quarter of itself.
        assert_eq!(Cut::looped(0, 600).fade_ms, 150);
        let shape = shape(Machine::Roomy);
        assert!(shape.height <= 720 && shape.fps <= 30);
        let line = args(shape, &cut, "libx264", Path::new("in.webm"), Path::new("out.mp4"))
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(line.contains("-ss 2.000") && line.contains("-an") && line.contains("-c:v libx264"), "{line}");
        assert!(line.contains("scale=-2:'trunc(min(720,ih)/2)*2'") && line.contains("fps=24"), "{line}");
        assert!(line.contains("trim=0:1.000") && line.contains("offset=2.000") && line.contains("-t 3.000"), "{line}");
    }

    #[test]
    fn bars_worth_cutting() {
        assert_eq!(
            crop_from("[Parsed_cropdetect_0] x1:0 crop=640:272:0:44\nlast crop=640:272:0:44\n").as_deref(),
            Some("crop=640:272:0:44")
        );
        assert_eq!(crop_from("crop=640:360:0:0\n"), None);
        assert_eq!(crop_from("nothing here"), None);
    }
}
