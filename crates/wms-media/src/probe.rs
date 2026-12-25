// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! ffprobe as a reader of files (LIB-014): its JSON becomes a [`MediaInfo`]. Also the questions asked of a file
//! past its header: where its picture really ends (LIB-103), where a copy would start, open-GOP encodes.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::describe::{
    bit_depth_from_pixel_format, is_interlaced, normalize_language, stereo_from_file_name, stereo_from_mode,
};
use crate::error::{MediaError, Result};
use crate::formats::file_input;
use crate::info::{AudioFacts, Chapter, Hdr, MediaInfo, Stereo3d, StreamInfo, StreamKind, VideoFacts};
use crate::proc::{self, RunOptions, args, run_checked};
use crate::tools::Tools;

/// The longest a file without a length is read to find it.
const MEASURE_TIME: Duration = Duration::from_secs(60);

/// What ffprobe is asked for. Side data (HDR, Dolby Vision, display matrix) comes with the streams.
const PROBE_ARGS: &[&str] =
    &["-v", "error", "-print_format", "json", "-show_format", "-show_streams", "-show_chapters"];

#[derive(Debug, Default, Deserialize)]
struct RawProbe {
    #[serde(default)]
    streams: Vec<RawStream>,
    #[serde(default)]
    format: RawFormat,
    #[serde(default)]
    chapters: Vec<RawChapter>,
}

#[derive(Debug, Default, Deserialize)]
struct RawFormat {
    #[serde(default)]
    format_name: String,
    duration: Option<String>,
    size: Option<String>,
    bit_rate: Option<String>,
    #[serde(default)]
    tags: BTreeMap<String, Value>,
}

#[derive(Debug, Default, Deserialize)]
struct RawChapter {
    start_time: Option<String>,
    end_time: Option<String>,
    #[serde(default)]
    tags: BTreeMap<String, Value>,
}

#[derive(Debug, Default, Deserialize)]
struct RawStream {
    #[serde(default)]
    index: u32,
    #[serde(default)]
    codec_type: String,
    #[serde(default)]
    codec_name: String,
    #[serde(default)]
    codec_tag_string: String,
    profile: Option<String>,
    level: Option<i64>,
    pix_fmt: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    sample_aspect_ratio: Option<String>,
    field_order: Option<String>,
    color_transfer: Option<String>,
    color_primaries: Option<String>,
    color_range: Option<String>,
    r_frame_rate: Option<String>,
    avg_frame_rate: Option<String>,
    bits_per_raw_sample: Option<String>,
    bits_per_sample: Option<u32>,
    bit_rate: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u32>,
    channel_layout: Option<String>,
    closed_captions: Option<i64>,
    #[serde(default)]
    disposition: BTreeMap<String, i64>,
    #[serde(default)]
    tags: BTreeMap<String, Value>,
    #[serde(default)]
    side_data_list: Vec<Value>,
}

/// Tags as lower-case keys and plain text.
fn tag_map(raw: &BTreeMap<String, Value>) -> BTreeMap<String, String> {
    raw.iter()
        .filter_map(|(k, v)| {
            let text = match v {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => return None,
            };
            Some((k.to_ascii_lowercase(), text))
        })
        .collect()
}

fn seconds_to_ms(text: &Option<String>) -> Option<i64> {
    let v: f64 = text.as_deref()?.trim().parse().ok()?;
    (v.is_finite() && v >= 0.0).then(|| (v * 1000.0).round() as i64)
}

fn number<T: std::str::FromStr>(text: &Option<String>) -> Option<T> {
    text.as_deref()?.trim().parse().ok()
}

/// "30000/1001" as (30000, 1001); None for "0/0".
fn fraction(text: &Option<String>) -> Option<(u32, u32)> {
    let (n, d) = text.as_deref()?.split_once('/')?;
    let (n, d): (u32, u32) = (n.trim().parse().ok()?, d.trim().parse().ok()?);
    (n > 0 && d > 0).then_some((n, d))
}

/// Some files give the ticks of their clock as the pictures in a second.
fn believable((n, d): (u32, u32)) -> bool {
    n / d.max(1) <= 1000
}

fn side_data_type(sd: &Value) -> &str {
    sd.get("side_data_type").and_then(Value::as_str).unwrap_or("")
}

/// Turns ffprobe's JSON into a [`MediaInfo`]. `path` is only used for the file's name, which can say a picture is 3D.
pub fn parse_ffprobe(json: &[u8], path: Option<&Path>) -> Result<MediaInfo> {
    let raw: RawProbe = serde_json::from_slice(json).map_err(|e| MediaError::BadOutput(e.to_string()))?;
    let name_stereo = path.and_then(|p| p.file_name()).and_then(|n| stereo_from_file_name(&n.to_string_lossy()));
    let mut format_tags = tag_map(&raw.format.tags);
    let mut encrypted = format_tags.keys().any(|k| is_encryption_word(k));
    let mut streams = Vec::with_capacity(raw.streams.len());
    for s in &raw.streams {
        let (info, enc) = convert_stream(s, name_stereo);
        encrypted |= enc;
        // Ogg and Opus keep their volume correction on the sound, not on the file.
        if info.kind == StreamKind::Audio {
            for (key, value) in tag_map(&s.tags) {
                if key.starts_with("replaygain_") || key.starts_with("r128_") {
                    format_tags.entry(key).or_insert(value);
                }
            }
        }
        streams.push(info);
    }
    let chapters = raw
        .chapters
        .iter()
        .filter_map(|c| {
            let start_ms = seconds_to_ms(&c.start_time)?;
            let end_ms = seconds_to_ms(&c.end_time).unwrap_or(start_ms);
            Some(Chapter { start_ms, end_ms, title: tag_map(&c.tags).remove("title").filter(|t| !t.is_empty()) })
        })
        .collect();
    Ok(MediaInfo {
        container: raw.format.format_name,
        duration_ms: seconds_to_ms(&raw.format.duration),
        bitrate: number(&raw.format.bit_rate),
        size: number(&raw.format.size),
        tags: format_tags,
        streams,
        chapters,
        encrypted,
    })
}

fn is_encryption_word(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    s.contains("encrypt") || s.contains("cenc") || s.contains("drm")
}

fn convert_stream(s: &RawStream, name_stereo: Option<Stereo3d>) -> (StreamInfo, bool) {
    let kind = match s.codec_type.as_str() {
        "video" => StreamKind::Video,
        "audio" => StreamKind::Audio,
        "subtitle" => StreamKind::Subtitle,
        "attachment" => StreamKind::Attachment,
        _ => StreamKind::Data,
    };
    let tags = tag_map(&s.tags);
    let disp = |k: &str| s.disposition.get(k).copied().unwrap_or(0) == 1;
    // Streams that hold encrypted samples say so by their sample entry, their side data or their tags.
    let encrypted = matches!(s.codec_tag_string.as_str(), "encv" | "enca" | "encs" | "enct")
        || tags.keys().any(|k| is_encryption_word(k))
        || s.side_data_list.iter().any(|sd| side_data_type(sd).to_ascii_lowercase().contains("encryption"));
    // As ffprobe writes it, in lower case ("avc1", "[0][0][0][0]" for none).
    let codec_tag = s.codec_tag_string.to_ascii_lowercase();
    let mut info = StreamInfo {
        index: s.index,
        kind,
        codec: s.codec_name.to_ascii_lowercase(),
        codec_tag,
        profile: s.profile.clone().filter(|p| !p.is_empty() && p != "unknown"),
        level: s.level.filter(|l| *l > 0).map(|l| l as i32),
        bitrate: number(&s.bit_rate),
        language: tags.get("language").and_then(|l| normalize_language(l)),
        title: tags.get("title").filter(|t| !t.is_empty()).cloned(),
        default: disp("default"),
        forced: disp("forced"),
        accessibility: disp("hearing_impaired") || disp("visual_impaired") || disp("captions") || disp("descriptions"),
        hearing_impaired: disp("hearing_impaired"),
        commentary: disp("comment"),
        video: None,
        audio: None,
        filename: if kind == StreamKind::Attachment { tags.get("filename").cloned() } else { None },
    };
    match kind {
        StreamKind::Video => info.video = Some(video_facts(s, &tags, name_stereo)),
        StreamKind::Audio => info.audio = Some(audio_facts(s)),
        _ => {}
    }
    (info, encrypted)
}

fn video_facts(s: &RawStream, tags: &BTreeMap<String, String>, name_stereo: Option<Stereo3d>) -> VideoFacts {
    let pix = s.pixel_format_text();
    let depth = number::<u8>(&s.bits_per_raw_sample)
        .filter(|d| *d > 0)
        .or_else(|| pix.as_deref().map(bit_depth_from_pixel_format))
        .unwrap_or(8);
    let transfer = s.color_transfer.clone().filter(|t| !t.is_empty() && t != "unknown");
    let sar = s.sample_aspect_ratio.clone().filter(|r| !matches!(r.as_str(), "" | "0:1" | "1:1" | "N/A"));
    let mut v = VideoFacts {
        width: s.width.unwrap_or(0),
        height: s.height.unwrap_or(0),
        sample_aspect: sar,
        frame_rate: fraction(&s.avg_frame_rate).filter(|r| believable(*r)).or_else(|| fraction(&s.r_frame_rate)),
        pixel_format: pix,
        bit_depth: Some(depth),
        interlaced: s.field_order.as_deref().is_some_and(is_interlaced),
        color_transfer: transfer.clone(),
        color_primaries: s.color_primaries.clone().filter(|t| !t.is_empty() && t != "unknown"),
        color_range: s.color_range.clone().filter(|t| !t.is_empty() && t != "unknown"),
        hdr: Vec::new(),
        dolby_vision: None,
        stereo: None,
        still: ["attached_pic", "still_image", "timed_thumbnails"]
            .iter()
            .any(|k| s.disposition.get(*k).copied().unwrap_or(0) == 1),
        closed_captions: s.closed_captions.unwrap_or(0) > 0,
        rotation: 0,
        variable_frame_rate: variable_rate(&s.avg_frame_rate, &s.r_frame_rate),
        mastering_display: None,
        content_light: None,
    };
    // HDR: the transfer function names the base layer; side data adds Dolby Vision and HDR10+.
    let mut dv = None;
    let mut plus = false;
    let mut stereo_side = None;
    for sd in &s.side_data_list {
        let kind = side_data_type(sd);
        let lower = kind.to_ascii_lowercase();
        if lower == "mastering display metadata" {
            v.mastering_display = mastering_display(sd);
        } else if lower == "content light level metadata" {
            v.content_light = content_light(sd);
        } else if lower.contains("dovi configuration") {
            let n = |k: &str| sd.get(k).and_then(Value::as_i64).unwrap_or(0) as u8;
            dv = Some((n("dv_profile"), n("dv_bl_signal_compatibility_id")));
        } else if lower.contains("hdr10+") || lower.contains("smpte2094-40") {
            plus = true;
        } else if lower == "stereo 3d" {
            let t = sd.get("type").and_then(Value::as_str).unwrap_or("");
            stereo_side = stereo_from_mode(t);
            if stereo_side.is_none()
                && sd.get("view").and_then(Value::as_str).is_some_and(|v| v != "2D")
                && t.contains("unspecified")
            {
                stereo_side = Some(Stereo3d::MultiView);
            }
        } else if lower == "display matrix"
            && let Some(r) = sd.get("rotation").and_then(Value::as_f64)
        {
            v.rotation = r.round() as i32;
        }
    }
    if v.rotation == 0
        && let Some(r) = tags.get("rotate").and_then(|r| r.parse::<i32>().ok())
    {
        v.rotation = r;
    }
    match transfer.as_deref() {
        Some("smpte2084") => v.hdr.push(Hdr::Hdr10),
        Some("arib-std-b67") => v.hdr.push(Hdr::Hlg),
        _ => {}
    }
    if let Some((profile, compat)) = dv {
        // A Dolby Vision file whose tags don't name the base layer says so in its record.
        if v.hdr.is_empty() {
            match compat {
                1 | 6 => v.hdr.push(Hdr::Hdr10),
                4 => v.hdr.push(Hdr::Hlg),
                _ => {}
            }
        }
        v.hdr.push(Hdr::DolbyVision);
        v.dolby_vision = Some((profile, compat));
    }
    if plus {
        v.hdr.push(Hdr::Hdr10Plus);
    }
    v.stereo = stereo_side.or_else(|| tags.get("stereo_mode").and_then(|m| stereo_from_mode(m))).or(name_stereo);
    v
}

impl RawStream {
    fn pixel_format_text(&self) -> Option<String> {
        self.pix_fmt.clone().filter(|p| !p.is_empty())
    }
}

/// A frame rate that varies: the average and the nominal rate differ by more than 1 percent.
fn variable_rate(avg: &Option<String>, nominal: &Option<String>) -> bool {
    let value = |f: (u32, u32)| f64::from(f.0) / f64::from(f.1);
    match (fraction(avg), fraction(nominal)) {
        (Some(a), Some(n)) => (value(a) - value(n)).abs() / value(n) > 0.01,
        _ => false,
    }
}

/// "a/b" read as a number.
fn ratio_of(v: &Value) -> Option<f64> {
    match v {
        Value::String(s) => match s.split_once('/') {
            Some((a, b)) => {
                let (a, b): (f64, f64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
                (b != 0.0).then(|| a / b)
            }
            None => s.trim().parse().ok(),
        },
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

/// Two side data values as whole numbers over `scale`: "x,y".
fn scaled_pair(sd: &Value, x: &str, y: &str, scale: f64) -> Option<String> {
    let (x, y) = (ratio_of(sd.get(x)?)?, ratio_of(sd.get(y)?)?);
    Some(format!("{},{}", (x * scale + 0.5) as i64, (y * scale + 0.5) as i64))
}

/// The mastering display in the form x265's `master-display` takes. The numbers are read as numbers, so nothing from
/// the file reaches a command line as text.
pub fn mastering_display(sd: &Value) -> Option<String> {
    let g = scaled_pair(sd, "green_x", "green_y", 50000.0)?;
    let b = scaled_pair(sd, "blue_x", "blue_y", 50000.0)?;
    let r = scaled_pair(sd, "red_x", "red_y", 50000.0)?;
    let w = scaled_pair(sd, "white_point_x", "white_point_y", 50000.0)?;
    let l = scaled_pair(sd, "max_luminance", "min_luminance", 10000.0)?;
    Some(format!("G({g})B({b})R({r})WP({w})L({l})"))
}

/// The content light level as x265's `max-cll` takes it.
pub fn content_light(sd: &Value) -> Option<String> {
    let mx = sd.get("max_content")?.as_i64()?;
    let av = sd.get("max_average")?.as_i64()?;
    Some(format!("{mx},{av}"))
}

fn audio_facts(s: &RawStream) -> AudioFacts {
    let depth = number::<u8>(&s.bits_per_raw_sample)
        .filter(|d| *d > 0)
        .or_else(|| s.bits_per_sample.filter(|d| *d > 0).map(|d| d as u8));
    let profile = s.profile.as_deref().unwrap_or("").to_ascii_lowercase();
    let codec = s.codec_name.as_str();
    // Object sound (Atmos in E-AC-3 or TrueHD, DTS:X) is in the profile ffprobe gives.
    let objects = (matches!(codec, "eac3" | "truehd") && profile.contains("atmos"))
        || (codec == "dts" && profile.contains("dts:x"));
    AudioFacts {
        channels: s.channels.unwrap_or(0),
        layout: s.channel_layout.clone().filter(|l| !l.is_empty()),
        sample_rate: number(&s.sample_rate),
        bit_depth: depth,
        objects,
        commentary: s.disposition.get("comment").copied().unwrap_or(0) == 1,
        original: s.disposition.get("original").copied().unwrap_or(0) == 1,
    }
}

/// Reads the time of the latest packet in `pts_time,duration_time` lines: the end of the picture (LIB-103).
pub fn last_packet_from(out: &str) -> Option<f64> {
    let mut end: Option<f64> = None;
    for line in out.lines() {
        let (pts, dur) = line.trim().split_once(',').unwrap_or((line.trim(), ""));
        let Ok(mut v) = pts.parse::<f64>() else { continue };
        if v < 0.0 || !v.is_finite() {
            continue;
        }
        if let Ok(d) = dur.parse::<f64>()
            && d > 0.0
        {
            v += d;
        }
        if end.is_none_or(|e| v > e) {
            end = Some(v);
        }
    }
    end
}

/// Reads trace_headers' account of one keyframe of H.264: IDR slices (NAL type 5) say closed, other slices (type 1)
/// with no IDR say open. `None` when it says neither.
pub fn open_gop_from(trace: &str) -> Option<bool> {
    let (mut idr, mut slice) = (false, false);
    for line in trace.lines().filter(|l| l.contains("nal_unit_type")) {
        match line.rsplit('=').next().map(str::trim) {
            Some("5") => idr = true,
            Some("1") => slice = true,
            _ => {}
        }
    }
    if idr {
        Some(false)
    } else if slice {
        Some(true)
    } else {
        None
    }
}

/// Reads the last `time=hh:mm:ss.xx` of FFmpeg's progress, in seconds; or, for a stream with no times at all, its
/// frames and frame rate.
pub fn measured_seconds_from(stderr: &str) -> Option<f64> {
    if let Some(i) = stderr.rfind("time=") {
        let t: String = stderr[i + 5..].chars().take_while(|c| c.is_ascii_digit() || *c == ':' || *c == '.').collect();
        let mut parts = t.split(':');
        if let (Some(h), Some(m), Some(s), None) = (parts.next(), parts.next(), parts.next(), parts.next())
            && let (Ok(h), Ok(m), Ok(s)) = (h.parse::<f64>(), m.parse::<f64>(), s.parse::<f64>())
        {
            return Some(h * 3600.0 + m * 60.0 + s);
        }
    }
    let frames = {
        let i = stderr.rfind("frame=")?;
        let t: String = stderr[i + 6..].trim_start().chars().take_while(char::is_ascii_digit).collect();
        t.parse::<f64>().ok()?
    };
    let fps = {
        // "25 fps" in the stream's line, not "fps=25" in the progress.
        let i = stderr.match_indices(" fps").map(|(i, _)| i).find(|i| stderr.as_bytes().get(i + 4) != Some(&b'='))?;
        let head = &stderr[..i];
        let start = head.rfind(|c: char| !(c.is_ascii_digit() || c == '.')).map_or(0, |p| p + 1);
        head[start..].parse::<f64>().ok()?
    };
    (fps > 0.0 && fps < 1000.0).then(|| frames / fps)
}

impl Tools {
    /// Reads a library file with ffprobe (LIB-014). A file ffprobe can't read is an error that says why.
    pub async fn probe(&self, path: &Path) -> Result<MediaInfo> {
        let json = self.probe_json(&file_input(path)).await?;
        parse_ffprobe(&json, Some(path))
    }

    /// Gives a file that doesn't say how long it is its length, by reading it through without decoding: a bare
    /// stream, a recording that was never finished. A picture has no length, and is left as it is.
    pub async fn with_length(&self, path: &Path, mut info: MediaInfo) -> MediaInfo {
        let picture = info.container.split(',').any(|c| c.ends_with("_pipe") || c == "image2");
        let timed = info.streams.iter().any(|s| match s.kind {
            StreamKind::Video => !s.video.as_ref().is_some_and(|v| v.still),
            StreamKind::Audio => true,
            _ => false,
        });
        if picture || !timed || info.duration_ms.is_some_and(|ms| ms > 0) {
            return info;
        }
        let _slot = self.probe_slots.acquire().await;
        let read = tokio::time::timeout(MEASURE_TIME, self.measure_duration_seconds(path)).await;
        info.duration_ms = read.ok().flatten().map(|s| (s * 1000.0).round() as i64);
        info
    }

    /// Reads input options built by the caller (a TV stream, a disc's list).
    pub async fn probe_input(&self, input: &[OsString]) -> Result<MediaInfo> {
        let json = self.probe_json(input).await?;
        parse_ffprobe(&json, None)
    }

    /// Reads the first bytes of a stream with ffprobe, which is given them on its standard input and nothing else:
    /// no path, no list. `head` is as much of the stream as the caller will spend (a few megabytes); `format` names
    /// the container (`mpeg`, `mpegts`) when it is known. What the bytes don't show (a duration, say) is left out.
    ///
    /// # Errors
    /// ffprobe could not be started, took too long, or found nothing it could read.
    pub async fn probe_bytes(&self, head: &[u8], format: Option<&str>) -> Result<MediaInfo> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let _slot = self.probe_slots.acquire().await.map_err(|_| MediaError::BadOutput("probe slots closed".into()))?;
        let mut a = args(PROBE_ARGS);
        a.extend(args(["-probesize", "8M", "-analyzeduration", "10M", "-protocol_whitelist", "pipe"]));
        if let Some(f) = format {
            a.extend(args(["-f", f]));
        }
        a.extend(args(["-i", "pipe:0"]));
        let name = "ffprobe".to_string();
        let mut child = crate::proc::Child::spawn_with_stdin(
            &self.ffprobe,
            &a,
            false,
            std::process::Stdio::piped(),
            std::process::Stdio::piped(),
            std::process::Stdio::null(),
        )?;
        let mut stdin = child.inner_mut().stdin.take();
        let mut stdout = child.inner_mut().stdout.take();
        let feed = async {
            if let Some(mut s) = stdin.take() {
                // ffprobe may stop reading once it has seen enough; a broken pipe is then fine.
                let _ = s.write_all(head).await;
                let _ = s.shutdown().await;
            }
        };
        let read = async {
            let mut out = Vec::new();
            if let Some(o) = stdout.as_mut() {
                o.take(8 << 20).read_to_end(&mut out).await.map(|_| out)
            } else {
                Ok(out)
            }
        };
        let work = async { tokio::join!(feed, read).1 };
        let out = match tokio::time::timeout(Duration::from_secs(60), work).await {
            Ok(Ok(o)) => o,
            Ok(Err(source)) => return Err(MediaError::Io { program: name, source }),
            Err(_) => {
                let _ = child.kill().await;
                return Err(MediaError::TimedOut { program: name, seconds: 60 });
            }
        };
        let _ = child.wait().await;
        parse_ffprobe(&out, None)
    }

    async fn probe_json(&self, input: &[OsString]) -> Result<Vec<u8>> {
        // Only a few at once: anyone signed in can ask for a title's details as often as they like.
        let _slot = self.probe_slots.acquire().await.map_err(|_| MediaError::BadOutput("probe slots closed".into()))?;
        let mut a = args(PROBE_ARGS);
        a.extend_from_slice(input);
        let out = run_checked(
            &self.ffprobe,
            &a,
            &RunOptions { timeout: Some(Duration::from_secs(120)), ..RunOptions::default() },
        )
        .await?;
        Ok(out.stdout)
    }

    /// Finds where a copy that starts at `sec` really starts: the first keyframe FFmpeg reaches after seeking there.
    pub async fn keyframe_near(&self, path: &Path, video_index: u32, sec: f64) -> Option<f64> {
        let mut a = args([
            "-v",
            "error",
            "-select_streams",
            &format!("v:{video_index}"),
            "-read_intervals",
            &format!("{sec:.3}%+#600"),
            "-show_entries",
            "packet=pts_time,flags",
            "-of",
            "csv=p=0",
        ]);
        a.extend(file_input(path));
        let out = self.quick(&self.ffprobe, &a).await?;
        String::from_utf8_lossy(&out.stdout).lines().find_map(|line| {
            let (pts, flags) = line.trim().split_once(',')?;
            if !flags.starts_with('K') {
                return None;
            }
            pts.parse::<f64>().ok().filter(|v| *v >= 0.0)
        })
    }

    /// When a file's picture really ends (LIB-103): the end of its last video packet, read from the end of the file
    /// (one seek, however long it is). A copy cut off part way, as an interrupted download leaves, still says the
    /// whole length in its header. `None` when it can't tell.
    pub async fn last_packet_seconds(&self, path: &Path, video_index: u32) -> Option<f64> {
        let mut a = args([
            "-v",
            "error",
            "-select_streams",
            &format!("v:{video_index}"),
            "-read_intervals",
            "99999999",
            "-show_entries",
            "packet=pts_time,duration_time",
            "-of",
            "csv=p=0",
        ]);
        a.extend(file_input(path));
        let out = self.quick(&self.ffprobe, &a).await?;
        last_packet_from(&String::from_utf8_lossy(&out.stdout))
    }

    /// As [`Tools::last_packet_seconds`], in milliseconds.
    pub async fn last_packet_ms(&self, path: &Path, video_index: u32) -> Option<i64> {
        self.last_packet_seconds(path, video_index).await.map(|s| (s * 1000.0).round() as i64)
    }

    /// Whether an H.264 file's keyframes are I-frames that aren't IDR frames (an open-GOP encode, as many Blu-ray
    /// encodes are), read from the keyframe at or before `at`. Such a file never gives a decoder that insists on an
    /// IDR a frame to start from. `None` when it can't tell.
    pub async fn open_gop(&self, path: &Path, video_index: u32, at: f64) -> Option<bool> {
        let mut a = args(["-hide_banner", "-nostdin", "-ss", &format!("{at:.3}"), "-noaccurate_seek"]);
        a.extend(file_input(path));
        a.extend(args([
            "-map",
            &format!("0:v:{video_index}"),
            "-frames:v",
            "1",
            "-c",
            "copy",
            "-bsf:v",
            "trace_headers",
            "-f",
            "null",
            "-",
        ]));
        let opts = RunOptions {
            stderr_head: 256 << 10,
            stderr_end: 0,
            timeout: Some(Duration::from_secs(60)),
            ..RunOptions::default()
        };
        let out = proc::run(&self.ffmpeg, &a, &opts).await.ok().filter(|o| o.success())?;
        open_gop_from(&out.stderr)
    }

    /// How long a file is, by reading it through without decoding: for what doesn't say (a bare stream with no
    /// container). `None` when it couldn't be found out.
    pub async fn measure_duration_seconds(&self, path: &Path) -> Option<f64> {
        let mut a = args(["-hide_banner", "-nostdin", "-stats"]);
        a.extend(file_input(path));
        a.extend(args(["-map", "0:v:0?", "-map", "0:a:0?", "-c", "copy", "-f", "null", "-"]));
        let opts = RunOptions {
            stderr_head: 0,
            stderr_end: 1 << 20,
            timeout: Some(Duration::from_secs(600)),
            ..RunOptions::default()
        };
        let out = proc::run(&self.ffmpeg, &a, &opts).await.ok().filter(|o| o.success())?;
        measured_seconds_from(&out.stderr).filter(|s| *s > 0.0)
    }

    async fn quick(&self, program: &Path, a: &[OsString]) -> Option<proc::Output> {
        let opts = RunOptions { timeout: Some(Duration::from_secs(60)), ..RunOptions::default() };
        proc::run(program, a, &opts).await.ok().filter(|o| o.success())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::tools::testing::{sample, tools};

    /// Workers have small stacks, and a debug build polls these in place: a future that grows past this has a
    /// buffer or a big local held across an await again (a 16 KB array did that once, and the scan overflowed).
    #[tokio::test]
    async fn what_reads_a_file_stays_small_as_a_future() {
        const LIMIT: usize = 8 << 10;
        let Some(t) = tools().await else { return };
        let path = Path::new("a.mkv");
        let input = [OsString::from("a.mkv")];
        let sizes = [
            ("probe", std::mem::size_of_val(&t.probe(path))),
            ("probe_input", std::mem::size_of_val(&t.probe_input(&input))),
            ("probe_json", std::mem::size_of_val(&t.probe_json(&input))),
            ("run", std::mem::size_of_val(&crate::proc::run(path, &input, &crate::proc::RunOptions::default()))),
        ];
        for (name, size) in sizes {
            assert!(size <= LIMIT, "{name} is {size} bytes as a future");
        }
    }

    fn video_json(extra: &str) -> String {
        format!(
            r#"{{"streams":[{{"index":0,"codec_type":"video","codec_name":"hevc","codec_tag_string":"HVC1","width":3840,"height":2160,"pix_fmt":"yuv420p10le","field_order":"progressive","avg_frame_rate":"24000/1001","r_frame_rate":"24000/1001","disposition":{{"default":1}} {extra}}}],"format":{{"format_name":"matroska,webm","duration":"7200.5","size":"100","bit_rate":"8"}}}}"#
        )
    }

    fn parse(json: &str) -> MediaInfo {
        parse_ffprobe(json.as_bytes(), None).unwrap()
    }

    #[test]
    fn volume_correction_on_the_sound_is_kept_with_the_files_tags() {
        let json = br#"{"streams":[{"index":0,"codec_type":"audio","codec_name":"opus",
            "tags":{"R128_TRACK_GAIN":"-1280","title":"Not this"}}],"format":{"format_name":"ogg"}}"#;
        let info = parse_ffprobe(json, None).unwrap();
        assert_eq!(info.tags.get("r128_track_gain").map(String::as_str), Some("-1280"));
        assert!(!info.tags.contains_key("title"));
    }

    #[test]
    fn hdr10_hlg_and_plain() {
        let v = |info: &MediaInfo| info.streams[0].video.clone().unwrap();
        let hdr10 =
            parse(&video_json(r#","color_transfer":"smpte2084","color_primaries":"bt2020","color_range":"tv""#));
        assert_eq!(v(&hdr10).hdr, vec![Hdr::Hdr10]);
        assert_eq!(v(&hdr10).bit_depth, Some(10));
        assert_eq!(v(&hdr10).frame_rate, Some((24000, 1001)));
        assert_eq!(hdr10.duration_ms, Some(7_200_500));
        assert_eq!(hdr10.streams[0].codec_tag, "hvc1");
        let hlg = parse(&video_json(r#","color_transfer":"arib-std-b67""#));
        assert_eq!(v(&hlg).hdr, vec![Hdr::Hlg]);
        let sdr = parse(&video_json(r#","color_transfer":"bt709""#));
        assert!(v(&sdr).hdr.is_empty());
    }

    /// The facts a conversion needs beyond the plain ones: variable rate, mastering display, content light, dispositions.
    #[test]
    fn conversion_facts() {
        let v = |info: &MediaInfo| info.streams[0].video.clone().unwrap();
        let steady = parse(&video_json(""));
        assert!(
            !v(&steady).variable_frame_rate
                && v(&steady).mastering_display.is_none()
                && v(&steady).content_light.is_none()
        );
        let json = video_json(
            r#","r_frame_rate":"25/1","avg_frame_rate":"20/1","color_transfer":"smpte2084","side_data_list":[{"side_data_type":"Mastering display metadata","red_x":"34000/50000","red_y":"16000/50000","green_x":"13250/50000","green_y":"34500/50000","blue_x":"7500/50000","blue_y":"3000/50000","white_point_x":"15635/50000","white_point_y":"16450/50000","min_luminance":"1/10000","max_luminance":"10000000/10000"},{"side_data_type":"Content light level metadata","max_content":1000,"max_average":400}]"#,
        );
        let json = json.replace(r#""avg_frame_rate":"24000/1001","r_frame_rate":"24000/1001","#, "");
        let info = parse(&json);
        assert!(v(&info).variable_frame_rate);
        assert_eq!(
            v(&info).mastering_display.as_deref(),
            Some("G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1)")
        );
        assert_eq!(v(&info).content_light.as_deref(), Some("1000,400"));
        let audio = r#"{"streams":[{"index":0,"codec_type":"audio","codec_name":"aac","channels":2,"disposition":{"comment":1,"original":1}},{"index":1,"codec_type":"audio","codec_name":"aac","channels":2,"disposition":{}}],"format":{"format_name":"matroska,webm"}}"#;
        let info = parse(audio);
        let a: Vec<_> = info.audio().map(|s| s.audio.clone().unwrap()).collect();
        assert!(a[0].commentary && a[0].original && !a[1].commentary && !a[1].original);
    }

    #[test]
    fn hdr10_plus_and_dolby_vision() {
        let plus = parse(&video_json(
            r#","color_transfer":"smpte2084","side_data_list":[{"side_data_type":"HDR Dynamic Metadata SMPTE2094-40 (HDR10+)"}]"#,
        ));
        assert_eq!(plus.streams[0].video.as_ref().unwrap().hdr, vec![Hdr::Hdr10, Hdr::Hdr10Plus]);
        let dv = parse(&video_json(
            r#","color_transfer":"smpte2084","side_data_list":[{"side_data_type":"DOVI configuration record","dv_profile":8,"dv_bl_signal_compatibility_id":1}]"#,
        ));
        let f = dv.streams[0].video.clone().unwrap();
        assert_eq!(f.hdr, vec![Hdr::Hdr10, Hdr::DolbyVision]);
        assert_eq!(f.dolby_vision, Some((8, 1)));
        // Profile 5 has no base layer others can show, and its tags say nothing.
        let p5 = parse(&video_json(
            r#","side_data_list":[{"side_data_type":"DOVI configuration record","dv_profile":5,"dv_bl_signal_compatibility_id":0}]"#,
        ));
        let f = p5.streams[0].video.clone().unwrap();
        assert_eq!((f.hdr, f.dolby_vision), (vec![Hdr::DolbyVision], Some((5, 0))));
        // A base layer named by the record alone.
        let hlg = parse(&video_json(
            r#","side_data_list":[{"side_data_type":"DOVI configuration record","dv_profile":8,"dv_bl_signal_compatibility_id":4}]"#,
        ));
        assert_eq!(hlg.streams[0].video.as_ref().unwrap().hdr, vec![Hdr::Hlg, Hdr::DolbyVision]);
    }

    #[test]
    fn interlace_depth_rotation_captions_and_covers() {
        let tt = parse(
            &video_json(r#","field_order":"tt","closed_captions":1,"bits_per_raw_sample":"10""#)
                .replace(r#""field_order":"progressive","#, ""),
        );
        let f = tt.streams[0].video.clone().unwrap();
        assert!(f.interlaced && f.closed_captions);
        assert_eq!(f.bit_depth, Some(10));
        let turned = parse(&video_json(r#","side_data_list":[{"side_data_type":"Display Matrix","rotation":-90}]"#));
        assert_eq!(turned.streams[0].video.as_ref().unwrap().rotation, -90);
        let old_tag = parse(&video_json(r#","tags":{"rotate":"90"}"#));
        assert_eq!(old_tag.streams[0].video.as_ref().unwrap().rotation, 90);
        let cover =
            parse(&video_json("").replace(r#""disposition":{"default":1}"#, r#""disposition":{"attached_pic":1}"#));
        assert!(cover.streams[0].video.as_ref().unwrap().still);
        assert!(cover.video().is_none() && cover.cover().is_some());
    }

    #[test]
    fn stereo_3d_from_side_data_tags_and_name() {
        let side = parse(&video_json(
            r#","side_data_list":[{"side_data_type":"Stereo 3D","type":"side by side","view":"packed"}]"#,
        ));
        assert_eq!(side.streams[0].video.as_ref().unwrap().stereo, Some(Stereo3d::SideBySide));
        let tag = parse(&video_json(r#","tags":{"stereo_mode":"top_bottom"}"#));
        assert_eq!(tag.streams[0].video.as_ref().unwrap().stereo, Some(Stereo3d::TopBottom));
        let named =
            parse_ffprobe(video_json("").as_bytes(), Some(Path::new("/m/The Paper Lantern (2011) 3D HSBS.mkv")))
                .unwrap();
        assert_eq!(named.streams[0].video.as_ref().unwrap().stereo, Some(Stereo3d::SideBySide));
        let plain =
            parse_ffprobe(video_json("").as_bytes(), Some(Path::new("/m/The Paper Lantern (2011).mkv"))).unwrap();
        assert_eq!(plain.streams[0].video.as_ref().unwrap().stereo, None);
    }

    /// The guard refuses what says it's encrypted; the tag stays as ffprobe writes it, in lower case.
    #[test]
    fn encryption_is_found_in_side_data_and_the_tag_is_kept() {
        for sd in ["Encryption init info", "ENCRYPTION INFO", "AVEncryptionInfo"] {
            let info = parse(&video_json(&format!(r#","side_data_list":[{{"side_data_type":"{sd}"}}]"#)));
            assert!(info.encrypted, "{sd}");
        }
        assert!(
            parse(&video_json(r#","codec_tag_string":"encv""#).replace(r#""codec_tag_string":"HVC1","#, "")).encrypted
        );
        let clear = parse(&video_json(r#","side_data_list":[{"side_data_type":"Display Matrix","rotation":0}]"#));
        assert!(!clear.encrypted);
        assert_eq!(clear.streams[0].codec_tag, "hvc1", "lower-cased, otherwise as ffprobe gives it");
        let none = parse(&video_json("").replace("HVC1", "[0][0][0][0]"));
        assert_eq!(none.streams[0].codec_tag, "[0][0][0][0]");
    }

    #[test]
    fn audio_dispositions_languages_chapters() {
        let json = br#"{"streams":[
          {"index":1,"codec_type":"audio","codec_name":"eac3","profile":"Dolby Digital Plus + Dolby Atmos","channels":6,"channel_layout":"5.1(side)","sample_rate":"48000",
           "tags":{"language":"fra","title":"Commentary"},"disposition":{"default":1,"forced":0,"visual_impaired":1}},
          {"index":2,"codec_type":"subtitle","codec_name":"subrip","tags":{"language":"und"},"disposition":{"forced":1,"hearing_impaired":1}}],
          "chapters":[{"start_time":"0.000000","end_time":"60.5","tags":{"title":"Start"}},{"start_time":"60.5","end_time":"120.0"}],
          "format":{"format_name":"x","tags":{"TITLE":"Hi","encryption_scheme":"cenc"}}}"#;
        let info = parse_ffprobe(json, None).unwrap();
        let a = &info.streams[0];
        assert_eq!(
            (a.language.as_deref(), a.default, a.accessibility, a.title.as_deref()),
            (Some("fre"), true, true, Some("Commentary"))
        );
        assert!(a.audio.as_ref().unwrap().objects);
        assert_eq!(crate::audio_format_name(a), "E-AC-3 Atmos 5.1");
        let s = &info.streams[1];
        assert_eq!((s.language.clone(), s.forced, s.accessibility), (None, true, true));
        assert_eq!(info.chapters.len(), 2);
        assert_eq!((info.chapters[0].end_ms, info.chapters[0].title.as_deref()), (60_500, Some("Start")));
        assert_eq!(info.tags.get("title").map(String::as_str), Some("Hi"));
        assert!(info.encrypted, "a format tag that names encryption");
        assert!(parse_ffprobe(b"not json", None).is_err());
    }

    /// Ported from the Go tests: the end of a file's picture is the end of its latest packet, whatever the order.
    #[test]
    fn last_packet_is_the_latest_end() {
        let end = last_packet_from("224.080000,0.040000\n226.080000,0.040000\n225.000000,0.040000\n").unwrap();
        assert!((226.11..=226.13).contains(&end), "{end}");
        assert!(last_packet_from("N/A,N/A\n\n").is_none(), "nothing read is not known");
    }

    #[test]
    fn open_gop_from_a_trace() {
        let idr = "[trace_headers @ 0x1] nal_unit_type 00101 = 5\n";
        let slice = "[trace_headers @ 0x1] nal_unit_type 00001 = 1\n";
        let sps = "[trace_headers @ 0x1] nal_unit_type 00111 = 7\n";
        assert_eq!(open_gop_from(&format!("{sps}{idr}")), Some(false));
        assert_eq!(open_gop_from(&format!("{sps}{slice}")), Some(true));
        assert_eq!(open_gop_from(&format!("{sps}{idr}{slice}")), Some(false));
        assert_eq!(open_gop_from(sps), None);
        assert_eq!(open_gop_from(""), None);
    }

    #[test]
    fn measured_time_and_frames() {
        assert_eq!(
            measured_seconds_from("frame=1 time=00:00:01.50 x\nframe=9 time=01:02:03.25 speed=9x"),
            Some(3723.25)
        );
        let raw = "frame=  250 fps=25 q=-1.0 size=N/A\n  Stream #0:0: Video: h264, yuv420p, 25 fps, 25 tbr";
        assert_eq!(measured_seconds_from(raw), Some(10.0));
        assert_eq!(measured_seconds_from("nothing"), None);
    }

    #[tokio::test]
    async fn real_probe_and_questions_about_a_file() {
        let Some(t) = tools().await else { return };
        let dir = tempfile::tempdir().unwrap();
        let src = [
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=25",
            "-t",
            "8",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-bf",
            "2",
        ];
        let with = |params: &str| -> Vec<String> {
            src.iter().map(|s| s.to_string()).chain(["-x264-params".into(), params.to_string()]).collect()
        };
        let make = |name: &str, params: &str| {
            let a = with(params);
            let a: Vec<&str> = a.iter().map(String::as_str).collect();
            sample(&t, dir.path(), name, &a)
        };
        let Some(closed) = make("closed.mkv", "keyint=50:min-keyint=50:scenecut=0") else { return };
        let info = t.probe(&closed).await.unwrap();
        assert_eq!(info.container, "matroska,webm");
        assert_eq!(info.video().unwrap().video.as_ref().unwrap().width, 320);
        assert!((info.duration_ms.unwrap() - 8000).abs() < 100);
        // Where a copy starting at 4.5 s really starts: the next keyframe.
        let k = t.keyframe_near(&closed, 0, 4.5).await.unwrap();
        assert!((k - 6.0).abs() < 0.05 || (k - 4.0).abs() < 0.05, "{k}");
        assert_eq!(t.open_gop(&closed, 0, 4.5).await, Some(false));
        if let Some(open) = make("open.mkv", "keyint=50:min-keyint=50:scenecut=0:open-gop=1") {
            assert_eq!(t.open_gop(&open, 0, 4.5).await, Some(true));
        }
        // LIB-103: a copy cut short still says its whole length, but its picture ends where the bytes do.
        let whole = t.last_packet_ms(&closed, 0).await.unwrap();
        assert!((whole - 8000).abs() <= 100, "{whole}");
        let ts = sample(&t, dir.path(), "full.ts", &["-i", closed.to_str().unwrap(), "-c", "copy"]).unwrap();
        let bytes = std::fs::read(&ts).unwrap();
        let cut = dir.path().join("cut.ts");
        std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
        let early = t.last_packet_ms(&cut, 0).await.unwrap();
        assert!(early > 1000 && early < 6000, "half the bytes end at {early}");
        // A bare stream says no length; reading it through finds it.
        let raw = sample(&t, dir.path(), "bare.h264", &["-i", closed.to_str().unwrap(), "-c:v", "copy", "-f", "h264"])
            .unwrap();
        let measured = t.measure_duration_seconds(&raw).await.unwrap();
        assert!((measured - 8.0).abs() < 0.5, "{measured}");
        assert!(t.probe(&dir.path().join("missing.mkv")).await.is_err());
    }

    /// A file that is really a list or a playlist opens nothing, and the message doesn't hold the format list.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_list_dressed_as_a_film_opens_nothing() {
        let Some(t) = tools().await else { return };
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("private.txt");
        std::fs::write(&secret, "TOPSECRET-MARKER a line of a private file\n".repeat(200)).unwrap();
        let real = sample(
            &t,
            dir.path(),
            "outside.ts",
            &["-f", "lavfi", "-i", "testsrc=s=64x64:r=5:d=1", "-c:v", "mpeg2video"],
        )
        .unwrap();
        let lib = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(&secret, lib.path().join("s.txt")).unwrap();
        std::os::unix::fs::symlink(&real, lib.path().join("v.ts")).unwrap();
        let pad = "# padding past what a probe reads\n".repeat(200);
        let cases = [
            ("text.mkv", format!("ffconcat version 1.0\nfile s.txt\n{pad}")),
            ("video.mkv", format!("ffconcat version 1.0\nfile v.ts\n{pad}")),
            ("hls.mp4", format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\nv.ts\n#EXT-X-ENDLIST\n{pad}")),
            ("meta.mkv", format!(";FFMETADATA1\ntitle=x\n{pad}")),
            ("as.txt", "TOPSECRET-MARKER a line\n".repeat(200)),
            ("sdp.mkv", "v=0\no=- 0 0 IN IP4 127.0.0.1\ns=x\nc=IN IP4 127.0.0.1\nt=0 0\nm=video 5004 RTP/AVP 96\na=rtpmap:96 H264/90000\n".to_string()),
            ("playlist.m3u", "#EXTM3U\n#EXTINF:1,\nv.ts\n".to_string()),
        ];
        for (name, body) in cases {
            let p = lib.path().join(name);
            std::fs::write(&p, body).unwrap();
            match t.probe(&p).await {
                Ok(i) => panic!("{name} opened, as {}", i.container),
                Err(e) => assert!(!e.to_string().contains("bethsoftvid"), "the whole list is in the message: {e}"),
            }
        }
    }

    /// A real file of every common kind goes on opening, and a picture with an odd name opens as itself.
    #[tokio::test]
    async fn real_files_still_open() {
        let Some(t) = tools().await else { return };
        let dir = tempfile::tempdir().unwrap();
        let video = ["-f", "lavfi", "-i", "testsrc=s=64x64:r=5:d=1", "-f", "lavfi", "-i", "sine=d=1"];
        let still = ["-f", "lavfi", "-i", "testsrc=s=64x64:r=5:d=1", "-frames:v", "1"];
        let sound = ["-f", "lavfi", "-i", "sine=d=1"];
        let cases: Vec<(&str, &[&str])> = vec![
            ("a.mkv", &video),
            ("a.mp4", &video),
            ("a.mov", &video),
            ("a.avi", &video),
            ("a.ts", &video),
            ("a.flv", &video),
            ("a.webm", &video),
            ("a.mp3", &sound),
            ("a.flac", &sound),
            ("a.wav", &sound),
            ("a.ogg", &sound),
            ("a.m4a", &sound),
            ("a.aac", &sound),
            ("a.mka", &sound),
            ("a.jpg", &still),
            ("a.png", &still),
            ("a.gif", &still),
            ("a.webp", &still),
            ("a.bmp", &still),
        ];
        for (name, a) in cases {
            if let Some(p) = sample(&t, dir.path(), name, a) {
                t.probe(&p).await.unwrap_or_else(|e| panic!("{name}: {e}"));
            }
        }
        let Some(pic) = sample(&t, dir.path(), "plain.jpg", &still) else { return };
        let bytes = std::fs::read(&pic).unwrap();
        for name in [
            "100% holiday.jpg",
            "a (1).jpg",
            "a, b.jpg",
            "x=y.jpg",
            "with'quote.jpg",
            "a%d.jpg",
            "b*.jpg",
            "c{1}.jpg",
            "d[1].jpg",
            "e?.jpg",
        ] {
            let p = dir.path().join(name);
            std::fs::write(&p, &bytes).unwrap();
            let info = t.probe(&p).await.unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(info.video().map(|v| v.video.as_ref().unwrap().width), Some(64), "{name}");
        }
    }
}
