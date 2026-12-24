// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! FFmpeg's command for a disc title: the HLS engine's own plan ([`crate::hls::command_line`]) with what the request
//! adds, and one for a single picture. Pure: nothing here starts a program.

use std::ffi::OsString;
use std::path::Path;

use wms_guard::Container;
use wms_media::{MediaInfo, PictureRange, picture_range};

use super::media::{DiscError, Media, Resolved, Start};
use crate::hls::filters::tone_map_to;
use crate::hls::{
    AudioSpec, Burn, CommandParams, EncoderChoice, HdrRange, HwChoice, Input, Quality, Spec, command_line,
};

/// What the host decides, not the disc module.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Segment length, seconds.
    pub segment_sec: f64,
    /// The owner's quality profile.
    pub quality: Quality,
    /// The encoder and the chip; `None` is the software encoder.
    pub hw: Option<HwChoice>,
    /// Processors this process may use.
    pub cpus: u32,
    /// Processors the machine has.
    pub host_cpus: u32,
    /// This FFmpeg knows `-readrate_initial_burst`.
    pub readrate_burst: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            segment_sec: 4.0,
            quality: Quality::default(),
            hw: None,
            cpus: 2,
            host_cpus: 2,
            readrate_burst: false,
        }
    }
}

/// The name FFmpeg gives a stream's format.
fn format_name(m: &Media) -> &'static str {
    if m.container == "mpegts" { "mpegts" } else { "mpeg" }
}

/// The id FFmpeg gives a stream: a PID as it is, a program stream's MPEG picture and sound ids with a leading 1
/// (0xE0 is 0x1E0), the private streams' own bytes (AC-3 at 0x80, PCM at 0xA0, subtitles at 0x20).
pub(crate) fn ffmpeg_id(container: Container, id: i64) -> String {
    let id = if container == Container::Mpeg && (0xC0..=0xEF).contains(&id) { 0x100 | id } else { id };
    format!("0x{id:x}")
}

/// What the stream's own facts say about HDR; `None` when they say nothing (no probe, no picture).
fn range_from(info: Option<&MediaInfo>) -> Option<PictureRange> {
    info?.video().filter(|v| v.video.is_some()).map(picture_range)
}

/// The picture's HDR range to map away, from the probe, else from what the module said.
fn tone_map(media: &Media, info: Option<&MediaInfo>) -> Option<HdrRange> {
    match range_from(info) {
        Some(PictureRange::Hdr10 | PictureRange::Dv5) => Some(HdrRange::Pq),
        Some(PictureRange::Hlg) => Some(HdrRange::Hlg),
        Some(PictureRange::Sdr) => None,
        None => media.hdr.then_some(HdrRange::Pq),
    }
}

/// The picture's height: the probe's, else the module's, 0 when neither.
fn source_height(media: &Media, info: Option<&MediaInfo>) -> u32 {
    let probed = info.and_then(|i| i.video()).and_then(|s| s.video.as_ref()).map_or(0, |v| v.height);
    if probed > 0 { probed } else { u32::try_from(media.picture_height).unwrap_or(0) }
}

/// The picture filters: deinterlacing and the aspect.
fn picture_filter(media: &Media) -> Option<String> {
    let mut f: Vec<&str> = Vec::new();
    if media.deinterlace {
        // The cheap one on a small machine; both give one picture per frame.
        f.push(if media.low_power { "yadif=0:-1:0" } else { "bwdif=0:-1:0" });
    }
    match media.aspect.as_str() {
        "4:3" => f.push("setdar=4/3"),
        "16:9" => f.push("setdar=16/9"),
        _ => {}
    }
    (!f.is_empty()).then(|| f.join(","))
}

/// The conversion as the HLS engine knows it.
fn spec(res: &Resolved, info: Option<&MediaInfo>, input: Input, s: &Settings) -> Spec {
    let media = res.media();
    let mut spec = Spec::new("disc", input, res.duration());
    spec.segment_sec = s.segment_sec;
    spec.growing = true;
    spec.quality = s.quality.clone();
    spec.video_filter = picture_filter(media);
    spec.tone_map = tone_map(media, info);
    spec.no_video = media.video == 0;
    let height = source_height(media, info);
    spec.height = (height > 0).then_some(height);
    let cap = u32::try_from(media.max_height).unwrap_or(0);
    spec.max_height = (cap > 0 && (height == 0 || cap < height)).then_some(cap);
    if let Some(v) = info.and_then(|i| i.video()) {
        spec.video_codec.clone_from(&v.codec);
        spec.pix_fmt = v.video.as_ref().and_then(|f| f.pixel_format.clone()).unwrap_or_default();
    }
    spec.audio = (media.audio > 0 || media.audio_first).then(|| {
        let mut a = AudioSpec::new(0);
        if media.front_only {
            a.filter = Some("pan=stereo|FL=FL|FR=FR".to_string());
        }
        a
    });
    if media.subtitle > 0 && media.video > 0 {
        spec.burn = Some(Burn { index: 0, text: false, file: None });
    }
    if media.low_power {
        spec.preset = Some("ultrafast".to_string());
    }
    if media.still_sec != 0.0 {
        // A clip that ends on a held picture: the last frame stays for as long as asked (ten minutes is "until the
        // viewer acts").
        let hold = if media.still_sec < 0.0 { 600.0 } else { media.still_sec };
        spec.hold_last_frame = true;
        spec.duration += hold;
    }
    spec
}

/// An input that is FFmpeg's standard input, passed by the guard on what the stream starts with.
///
/// # Errors
/// [`DiscError::Refused`] when the head already shows encryption.
pub fn pipe_input(head: &[u8]) -> Result<Input, DiscError> {
    Ok(Input::file(wms_guard::check_stream("pipe:0", head, None)?))
}

/// Puts the request's own choices into the arguments the engine made: the format, the stream ids, where to begin.
fn patch(mut args: Vec<OsString>, res: &Resolved, skip: f64) -> Vec<OsString> {
    let media = res.media();
    let container = res.plan().container();
    // Stream ids: the engine counts streams (`0:v:0`); a disc names them.
    let pins =
        [("0:v:0", media.video), ("0:a:0", if media.audio_first { 0 } else { media.audio }), ("0:s:0", media.subtitle)];
    for a in &mut args {
        let Some(text) = a.to_str() else { continue };
        let mut text = text.to_string();
        for (from, id) in pins {
            if id > 0 && text.contains(from) {
                text = text.replace(from, &format!("0:#{}", ffmpeg_id(container, id)));
            }
        }
        *a = text.into();
    }
    // The input's options end at its `-i`.
    let at = args.iter().position(|a| a == "-i").unwrap_or(0);
    let mut head: Vec<OsString> = args[..at].to_vec();
    // The engine seeks an input with `-ss`; a pipe can't seek, and FFmpeg then loses every picture. The bytes begin
    // at the segment that holds the time, so the rest of the way is skipped on the output side (`-ss` after the
    // input), where FFmpeg decodes and drops until the time.
    if let Some(i) = head.iter().position(|a| a == "-ss") {
        head.drain(i..(i + 2).min(head.len()));
    }
    // An input of a known format, with room to find its streams.
    head.extend(["-f", format_name(media), "-probesize", "20M", "-analyzeduration", "10M"].map(OsString::from));
    let mut rest = args.split_off(at);
    // `-i` and the input itself.
    head.extend(rest.drain(..2.min(rest.len())));
    if skip > 0.0 {
        head.extend(["-ss".to_string(), format!("{skip:.3}")].map(OsString::from));
    }
    head.extend(rest);
    head
}

/// FFmpeg's arguments for the stream from HLS segment `from_seg` on, and where in the title's bytes to read from.
/// The disc's input is FFmpeg's standard input (`input` comes from [`pipe_input`]); the bytes must be those of
/// `res.plan().open(start.byte)`.
#[must_use]
pub fn hls_args(
    res: &Resolved,
    info: Option<&MediaInfo>,
    input: Input,
    dir: &Path,
    from_seg: u32,
    s: &Settings,
) -> (Vec<OsString>, Start) {
    let spec = spec(res, info, input, s);
    let at = f64::from(from_seg) * spec.segment_len();
    let start = res.locate(at);
    let hw = s.hw.clone().unwrap_or_else(|| {
        HwChoice::software(EncoderChoice::software(&spec.target_codec, &spec.quality, spec.preset.as_deref(), false))
    });
    let params = CommandParams {
        dir,
        hw: &hw,
        rate: 1.0,
        readrate_burst: s.readrate_burst,
        cpus: s.cpus,
        host_cpus: s.host_cpus,
    };
    let line = command_line(&spec, from_seg, &params);
    (patch(line.args, res, start.skip_sec), start)
}

/// FFmpeg's arguments for one JPEG of the picture, from the start of the bytes read: FFmpeg skips `skip` seconds, takes
/// the next picture, and writes it to its standard output. No sound.
#[must_use]
pub fn still_args(res: &Resolved, info: Option<&MediaInfo>, skip: f64) -> Vec<OsString> {
    let media = res.media();
    let mut vf: Vec<String> = Vec::new();
    if let Some(f) = picture_filter(media) {
        vf.push(f);
    }
    vf.push("scale=trunc(iw*sar/2)*2:trunc(ih/2)*2".to_string());
    let height = source_height(media, info);
    let cap = u32::try_from(media.max_height).unwrap_or(0);
    match tone_map(media, info) {
        Some(r) => vf.push(tone_map_to(r, cap)),
        None if cap > 0 && (height == 0 || cap < height) => vf.push(format!("scale=-2:'min(ih,{cap})'")),
        None => {}
    }
    vf.push("setsar=1".to_string());
    vf.push("format=yuvj420p".to_string());
    let mut a: Vec<String> = ["-hide_banner", "-loglevel", "error", "-nostdin", "-y"].map(String::from).to_vec();
    a.extend(["-f", format_name(media), "-probesize", "20M", "-analyzeduration", "10M"].map(String::from));
    a.extend(["-protocol_whitelist", "pipe", "-i", "pipe:0"].map(String::from));
    if skip > 0.0 {
        a.extend(["-ss".to_string(), format!("{skip:.3}")]); // after the input: a pipe can't seek
    }
    let map = if media.video > 0 {
        format!("0:#{}", ffmpeg_id(res.plan().container(), media.video))
    } else {
        "0:v:0".to_string()
    };
    a.extend(["-map".to_string(), map, "-an".to_string(), "-sn".to_string()]);
    a.extend(["-frames:v", "1"].map(String::from));
    a.extend(["-vf".to_string(), vf.join(",")]);
    a.extend(["-q:v", "3", "-c:v", "mjpeg", "-f", "image2pipe", "pipe:1"].map(String::from));
    a.into_iter().map(OsString::from).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::disc::{ListedFile, Segment};
    use wms_media::{StreamInfo, StreamKind, VideoFacts};

    fn resolved(f: impl Fn(&mut Media)) -> (tempfile::TempDir, Resolved) {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.vob");
        std::fs::write(&p, vec![0u8; 16384]).unwrap();
        let mut m = Media {
            kind: "clip".into(),
            container: "mpeg".into(),
            files: vec!["a.vob".into()],
            extents: vec![[0, 0, 8192], [0, 8192, 8192]],
            segments: vec![
                Segment { bytes: 8192, start_sec: 0.0, duration_sec: 8.0, base_pts: -1 },
                Segment { bytes: 8192, start_sec: 8.0, duration_sec: 8.0, base_pts: -1 },
            ],
            video: 0xE0,
            audio: 0x80,
            duration_sec: 16.0,
            ..Media::default()
        };
        f(&mut m);
        let r = m.resolve(&[ListedFile { name: "a.vob".into(), path: p }]).unwrap();
        (dir, r)
    }

    fn args_of(res: &Resolved, info: Option<&MediaInfo>, seg: u32) -> (Vec<String>, Start) {
        let input = pipe_input(&[0, 0, 1, 0xBA]).unwrap();
        let (a, s) = hls_args(res, info, input, Path::new("/t/disc"), seg, &Settings::default());
        (a.iter().map(|x| x.to_string_lossy().into_owned()).collect(), s)
    }

    fn after<'a>(a: &'a [String], flag: &str) -> &'a str {
        let i = a.iter().position(|x| x == flag).unwrap_or_else(|| panic!("no {flag} in {a:?}"));
        &a[i + 1]
    }

    fn info(transfer: &str, height: u32) -> MediaInfo {
        let v = StreamInfo {
            index: 0,
            kind: StreamKind::Video,
            codec: "mpeg2video".into(),
            codec_tag: String::new(),
            profile: None,
            level: None,
            bitrate: None,
            language: None,
            title: None,
            default: false,
            forced: false,
            accessibility: false,
            hearing_impaired: false,
            commentary: false,
            video: Some(VideoFacts {
                height,
                width: 720,
                color_transfer: Some(transfer.into()),
                ..VideoFacts::default()
            }),
            audio: None,
            filename: None,
        };
        MediaInfo { streams: vec![v], ..MediaInfo::default() }
    }

    /// The disc is FFmpeg's standard input and nothing else: no path, no list.
    #[test]
    fn the_input_is_the_pipe() {
        let (_d, r) = resolved(|_| {});
        let (a, _) = args_of(&r, None, 0);
        assert_eq!(after(&a, "-i"), "pipe:0");
        assert_eq!(a.iter().filter(|x| *x == "-i").count(), 1);
        assert_eq!(after(&a, "-f"), "mpeg");
        assert!(!a.iter().any(|x| x.contains("concat") || x.contains(".vob") || x.contains("ffconcat")), "{a:?}");
        assert!(a.iter().position(|x| x == "-f").unwrap() < a.iter().position(|x| x == "-i").unwrap());
        let (_d, r) = resolved(|m| {
            m.container = "mpegts".into();
            m.video = 0x1011;
            m.audio = 0x1100;
        });
        let (a, _) = args_of(&r, None, 0);
        assert_eq!(after(&a, "-f"), "mpegts");
        assert!(a.contains(&"0:#0x1011".to_string()) && a.contains(&"0:#0x1100?".to_string()), "{a:?}");
    }

    /// The module's stream ids pick the streams.
    #[test]
    fn stream_ids_pick_streams() {
        let (_d, r) = resolved(|_| {});
        let (a, _) = args_of(&r, None, 0);
        assert!(a.contains(&"0:#0x1e0".to_string()), "{a:?}");
        assert!(a.contains(&"0:#0x80?".to_string()), "{a:?}");
        assert!(!a.iter().any(|x| x.contains("0:v:0") || x.contains("0:a:0")));
        // The first sound that shows up, and no sound at all.
        let (_d, r) = resolved(|m| {
            m.audio = 0;
            m.audio_first = true;
        });
        assert!(args_of(&r, None, 0).0.contains(&"0:a:0?".to_string()));
        let (_d, r) = resolved(|m| m.audio = 0);
        let (a, _) = args_of(&r, None, 0);
        assert!(a.contains(&"-an".to_string()));
        // A subtitle stream is drawn in, by its id.
        let (_d, r) = resolved(|m| m.subtitle = 0x20);
        let (a, _) = args_of(&r, None, 0);
        assert!(after(&a, "-filter_complex").contains("[0:#0x20]"), "{a:?}");
        assert_eq!(ffmpeg_id(Container::Mpeg, 0xC0), "0x1c0");
        assert_eq!(ffmpeg_id(Container::Mpeg, 0xA0), "0xa0");
        assert_eq!(ffmpeg_id(Container::MpegTs, 0xE0), "0xe0");
    }

    /// Seeking begins at the segment that holds the time and skips into it; the output keeps the title's clock.
    #[test]
    fn a_seek_starts_in_its_segment() {
        let (_d, r) = resolved(|_| {});
        // Segment 3 of 4-second segments starts at 12 s: the second disc segment (8 s), 4 s in.
        let (a, s) = args_of(&r, None, 3);
        assert_eq!((s.byte, s.segment), (8192, 1));
        assert_eq!(s.skip_sec, 4.0);
        let ss: Vec<_> = a.iter().enumerate().filter(|(_, x)| *x == "-ss").map(|(i, _)| i).collect();
        assert_eq!(ss.len(), 1, "{a:?}");
        assert!(ss[0] > a.iter().position(|x| x == "-i").unwrap(), "a pipe can't seek: the skip is the output's");
        assert_eq!(a[ss[0] + 1], "4.000");
        assert_eq!(after(&a, "-output_ts_offset"), "12.000");
        assert_eq!(after(&a, "-start_number"), "3");
        // From the start there is nothing to skip.
        let (a, _) = args_of(&r, None, 0);
        assert!(!a.contains(&"-ss".to_string()));
        assert_eq!(after(&a, "-start_number"), "0");
    }

    /// Deinterlacing, the aspect, the size and the cheap settings follow the request.
    #[test]
    fn the_options_follow_the_request() {
        let (_d, r) = resolved(|m| {
            m.deinterlace = true;
            m.aspect = "16:9".into();
            m.max_height = 480;
            m.picture_height = 1080;
        });
        let (a, _) = args_of(&r, None, 0);
        let vf = after(&a, "-vf");
        assert!(vf.starts_with("bwdif=0:-1:0,setdar=16/9,scale=trunc(iw*sar/2)*2:trunc(ih/2)*2"), "{vf}");
        assert!(vf.contains("min(ih,480)"), "{vf}");
        assert_eq!(after(&a, "-preset"), "veryfast");
        let (_d, r) = resolved(|m| {
            m.deinterlace = true;
            m.low_power = true;
            m.aspect = "4:3".into();
        });
        let (a, _) = args_of(&r, None, 0);
        assert!(after(&a, "-vf").starts_with("yadif=0:-1:0,setdar=4/3"));
        assert_eq!(after(&a, "-preset"), "ultrafast");
        // Taller than asked for is brought down; shorter is left alone.
        let (_d, r) = resolved(|m| m.max_height = 720);
        assert!(!after(&args_of(&r, Some(&info("bt709", 480)), 0).0, "-vf").contains("min(ih"));
        assert!(after(&args_of(&r, Some(&info("bt709", 1080)), 0).0, "-vf").contains("min(ih,720)"));
        // Karaoke without vocals: the front channels only.
        let (_d, r) = resolved(|m| m.front_only = true);
        assert!(after(&args_of(&r, None, 0).0, "-af").contains("pan=stereo|FL=FL|FR=FR"));
        // A held last picture.
        let (_d, r) = resolved(|m| m.still_sec = 5.0);
        assert!(after(&args_of(&r, None, 0).0, "-vf").contains("tpad=stop_mode=clone"));
    }

    /// The probe decides about tone mapping; what the module said is only for when the probe can't tell.
    #[test]
    fn tone_mapping_follows_the_stream() {
        let tone = |m: &Media, i: Option<&MediaInfo>| tone_map(m, i);
        let hdr = Media { hdr: true, ..Media::default() };
        let sdr = Media::default();
        assert_eq!(tone(&sdr, Some(&info("smpte2084", 1080))), Some(HdrRange::Pq));
        assert_eq!(tone(&sdr, Some(&info("arib-std-b67", 1080))), Some(HdrRange::Hlg));
        // The probe says ordinary: the module's word doesn't override it.
        assert_eq!(tone(&hdr, Some(&info("bt709", 1080))), None);
        // The probe can't tell (nothing, or no picture): the module's word is used.
        assert_eq!(tone(&hdr, None), Some(HdrRange::Pq));
        assert_eq!(tone(&hdr, Some(&MediaInfo::default())), Some(HdrRange::Pq));
        assert_eq!(tone(&sdr, None), None);
        let (_d, r) = resolved(|_| {});
        let (a, _) = args_of(&r, Some(&info("smpte2084", 2160)), 0);
        assert!(after(&a, "-vf").contains("tonemap=tonemap=hable"), "{a:?}");
    }

    /// One picture: the pipe, one frame, no sound, no path.
    #[test]
    fn a_still_is_one_picture() {
        let (_d, r) = resolved(|m| {
            m.aspect = "4:3".into();
            m.max_height = 360;
        });
        let a: Vec<String> = still_args(&r, None, 2.5).iter().map(|x| x.to_string_lossy().into_owned()).collect();
        assert_eq!(after(&a, "-i"), "pipe:0");
        assert_eq!(after(&a, "-frames:v"), "1");
        assert_eq!(after(&a, "-ss"), "2.500");
        assert!(a.iter().position(|x| x == "-ss") > a.iter().position(|x| x == "-i"));
        assert!(a.contains(&"-an".to_string()) && a.contains(&"pipe:1".to_string()));
        assert_eq!(after(&a, "-map"), "0:#0x1e0");
        assert!(after(&a, "-vf").contains("setdar=4/3") && after(&a, "-vf").contains("min(ih,360)"));
    }
}
