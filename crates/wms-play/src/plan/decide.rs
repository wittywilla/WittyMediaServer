// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The plan itself: [`plan`] turns what the file holds, what the device can play and what was asked into a [`Plan`].

use serde::{Deserialize, Serialize};
use wms_media::MediaInfo;

use super::device::{AudioSupport, DolbyVisionProfile, HdrFormat, PlaybackDevice, VideoSupport};
use super::explain::{ExplainInput, Explanation, explain};
use super::quality::{Choice, Limits, fit_height, size_class, smallest, split_total_kbps};
use super::reason::{PlanReason, ReasonCode};
use super::resume::{ResumeKind, SavedProgress, resume_point};
use super::source::{AudioView, Source, SubtitleView, VideoView, canon_codec, container_matches, is_text_subtitle};
use super::streaming::{
    ROBUST_SEGMENT_SEC, STANDARD_SEGMENT_SEC, StreamMode, StreamPlan, choose_stream_mode, explain_streaming,
    fits_robust, hints, robust_ladder,
};
use super::tracks::{AudioCandidate, SubtitleCandidate, choose_tracks};

/// Codecs HLS can carry unchanged. MP3 isn't one: a browser plays an MP3 file, but refuses MP3 in the MP4 pieces of a
/// stream.
const HLS_VIDEO: [&str; 4] = ["h264", "hevc", "vp9", "av1"];
const HLS_AUDIO: [&str; 6] = ["aac", "ac3", "eac3", "flac", "alac", "opus"];
/// What sound is converted to: what every device plays in a stream.
const CONVERTED_SOUND: &str = "aac";
/// Video codecs a converted picture may use, best first.
const CONVERT_VIDEO: [&str; 4] = ["h264", "hevc", "vp9", "av1"];

/// How the title reaches the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Method {
    /// The file as it is.
    Direct,
    /// Only the wrapper changes (HLS); the picture is copied, the sound copied or converted.
    Remux,
    /// The picture, the sound or both are converted.
    Transcode,
}

/// What happens to the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VideoAction {
    /// Passed on untouched.
    Copy,
    /// Converted to `target`.
    Convert,
}

/// What happens to the sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AudioAction {
    /// Passed on untouched.
    Copy,
    /// Converted.
    Convert,
}

/// How a subtitle track reaches the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SubtitleDelivery {
    /// None chosen.
    None,
    /// Inside the file; the player draws it.
    Embedded,
    /// A separate text file the player draws.
    Sidecar,
    /// A WebVTT rendition in the HLS master playlist.
    Hls,
    /// Drawn into the picture by the server.
    Burn,
}

/// Which subtitles the viewer wants.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SubtitleWish {
    /// Nothing named: the language preferences decide, else a forced track.
    #[default]
    Auto,
    /// Subtitles off.
    Off,
    /// This track (position among the file's subtitle tracks).
    Track(u32),
}

/// A track of the file: its position among tracks of its kind, and FFmpeg's stream index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackRef {
    /// Position among the tracks of its kind, from 0, as FFmpeg counts them: a cover is a picture to it.
    pub ordinal: u32,
    /// FFmpeg's stream index in the file.
    pub stream_index: u32,
}

/// What the viewer, the account and the owner asked for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRequest {
    /// Where to start; None means resume (see `saved`).
    pub position_ms: Option<u64>,
    /// What this account saved for the title.
    pub saved: Option<SavedProgress>,
    /// The kind of title, for the resume rule.
    pub resume_kind: ResumeKind,
    /// The most the connection can carry (contract `maxBitrateKbps`).
    pub max_bitrate_kbps: Option<u32>,
    /// Sound track wanted (position among sound tracks).
    pub audio_track: Option<u32>,
    /// Subtitles wanted.
    pub subtitle: SubtitleWish,
    /// Preferred sound language when no track is named.
    pub audio_language: String,
    /// Preferred subtitle language when no track is named.
    pub subtitle_language: String,
    /// The viewer's quality choice.
    pub choice: Choice,
    /// What the owner allows this device.
    pub limits: Limits,
    /// What the owner allows viewers away from home.
    pub remote_limits: Limits,
    /// The viewer is away from home.
    pub remote: bool,
    /// The owner's Direct Play setting.
    pub allow_direct: bool,
    /// The client asked for a conversion.
    pub force_transcode: bool,
    /// The client wants the subtitle in the picture.
    pub burn_subtitle: bool,
    /// The viewer wants styled (ASS) subtitles kept as they are: burned in unless the device draws them styled.
    pub keep_styling: bool,
    /// Show one eye of a 3D picture.
    pub flatten_3d: bool,
    /// Which video stream of the file, when it has several.
    pub video_track: u32,
    /// How many files a split film is stored in; 0 or 1 is an ordinary file.
    pub file_parts: u32,
    /// The server's streaming setting.
    pub server_stream_mode: Option<StreamMode>,
    /// The owner's rate for converted stereo sound, kbit/s; 0 is the usual one.
    pub audio_kbps: u32,
    /// The device's own choice.
    pub device_stream_mode: Option<StreamMode>,
    /// What the connection carried in the player's test.
    pub measured_kbps: Option<u32>,
    /// It is a song: only its sound is wanted, so having no picture is no reason to convert it.
    pub song: bool,
}

impl Default for PlanRequest {
    fn default() -> Self {
        PlanRequest {
            position_ms: None,
            saved: None,
            resume_kind: ResumeKind::Video,
            max_bitrate_kbps: None,
            audio_track: None,
            subtitle: SubtitleWish::Auto,
            audio_language: String::new(),
            subtitle_language: String::new(),
            choice: Choice::default(),
            limits: Limits::default(),
            remote_limits: Limits::default(),
            remote: false,
            allow_direct: true,
            force_transcode: false,
            burn_subtitle: false,
            keep_styling: false,
            flatten_3d: false,
            video_track: 0,
            file_parts: 0,
            server_stream_mode: None,
            audio_kbps: 0,
            device_stream_mode: None,
            measured_kbps: None,
            song: false,
        }
    }
}

/// What a converted picture becomes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoTarget {
    /// h264 unless HDR is kept (hevc).
    pub codec: String,
    /// Width to scale to; None when the size stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Height to scale to; None when the size stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// The picture's own rate cap (the total cap less the sound); None means the encoder's quality setting decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate_kbps: Option<u32>,
    /// 8, or 10 when HDR is kept.
    pub bit_depth: u8,
    /// HDR converted to SDR because the display can't show it.
    pub tone_map: bool,
    /// The HDR format kept, when the device shows it and the picture is converted anyway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hdr: Option<HdrFormat>,
}

/// The picture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoPlan {
    /// Copy or convert.
    pub action: VideoAction,
    /// Which video stream.
    pub track: TrackRef,
    /// The source codec.
    pub source_codec: String,
    /// What it becomes, when converted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<VideoTarget>,
}

/// The sound.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioPlan {
    /// Copy or convert.
    pub action: AudioAction,
    /// The source codec.
    pub source_codec: String,
    /// The codec sent: the source's when copied, else the target (aac).
    pub codec: String,
    /// Channels sent.
    pub channels: u32,
    /// Bitrate of converted sound; None when copied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate_kbps: Option<u32>,
}

/// The subtitles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitlePlan {
    /// How they reach the screen.
    pub delivery: SubtitleDelivery,
    /// For a sidecar: the format the file is sent in (webvtt, or ass when kept styled).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
}

/// How a title plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// Direct, remux or transcode.
    pub method: Method,
    /// Why it isn't direct; empty when it is.
    pub reasons: Vec<PlanReason>,
    /// The picture; None for a sound-only file.
    pub video: Option<VideoPlan>,
    /// The sound; None when the file has none.
    pub audio: Option<AudioPlan>,
    /// The sound track chosen.
    pub audio_track: Option<TrackRef>,
    /// The subtitle track chosen.
    pub subtitle_track: Option<TrackRef>,
    /// How the subtitles are shown.
    pub subtitle: SubtitlePlan,
    /// HLS segments are fragmented MP4 (always, when HLS is used).
    pub fmp4: bool,
    /// The total rate cap in kbit/s (picture and sound), when any limit applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_total_kbps: Option<u32>,
    /// How it is streamed.
    pub stream: StreamPlan,
    /// Where to start.
    pub position_ms: u64,
    /// Where the resume rule says to start (0 = from the beginning).
    pub resume_ms: u64,
    /// The same in words.
    pub explanation: Explanation,
}

impl Plan {
    /// Whether the picture is tone mapped from HDR to SDR.
    pub fn tone_map(&self) -> bool {
        self.video.as_ref().and_then(|v| v.target.as_ref()).is_some_and(|t| t.tone_map)
    }

    /// Whether subtitles are burned into the picture.
    pub fn burns_subtitles(&self) -> bool {
        self.subtitle.delivery == SubtitleDelivery::Burn
    }

    /// Whether a reason is among the plan's.
    pub fn has_reason(&self, code: ReasonCode) -> bool {
        self.reasons.iter().any(|r| r.code == code)
    }
}

/// The device narrowed by the viewer's choice: a preferred codec keeps only that one, stereo means more channels are converted.
fn narrowed(device: &PlaybackDevice, choice: &Choice) -> PlaybackDevice {
    let mut d = device.cleaned();
    if !choice.video_codec.is_empty() {
        d.video.retain(|v| v.codec == choice.video_codec);
    }
    match choice.audio_channels {
        2 => {
            for a in &mut d.audio {
                a.max_channels = Some(a.max_channels.map_or(2, |m| m.min(2)));
            }
            d.surround = false;
        }
        6 => d.surround = true,
        _ => {}
    }
    d
}

/// What the device shows, from the support entry for a codec, or every entry's when the codec has none.
fn hdr_sets(device: &PlaybackDevice, entry: Option<&VideoSupport>) -> (Vec<HdrFormat>, Vec<DolbyVisionProfile>) {
    match entry {
        Some(e) => (e.hdr.clone(), e.dolby_vision_profiles.clone()),
        None => (
            device.video.iter().flat_map(|v| v.hdr.iter().copied()).collect(),
            device.video.iter().flat_map(|v| v.dolby_vision_profiles.iter().copied()).collect(),
        ),
    }
}

struct RangeInfo {
    /// The picture is HDR the device would have to show (or tone map).
    is_hdr: bool,
    /// The device shows it as it is.
    plays: bool,
    /// An HDR format a re-encoded picture can keep.
    keep: Option<HdrFormat>,
}

fn dolby_profile(p: u8, compat: u8) -> Option<DolbyVisionProfile> {
    match (p, compat) {
        (5, _) => Some(DolbyVisionProfile::P5),
        (7, _) => Some(DolbyVisionProfile::P7),
        (8, 2) => Some(DolbyVisionProfile::P82),
        (8, 4) => Some(DolbyVisionProfile::P84),
        (8, _) => Some(DolbyVisionProfile::P81),
        (10, _) => Some(DolbyVisionProfile::P10),
        _ => None,
    }
}

fn range_info(
    v: &VideoView,
    formats: &[HdrFormat],
    dv_profiles: &[DolbyVisionProfile],
    display: Option<&super::device::DisplaySupport>,
) -> RangeInfo {
    let allowed = |f: HdrFormat| formats.contains(&f) && display.is_none_or(|d| d.hdr.contains(&f));
    let mut base = v.hdr.clone();
    let dv = v.dolby_vision;
    if let Some((_, compat)) = dv {
        let b = match compat {
            1 | 6 => Some(HdrFormat::Hdr10),
            4 => Some(HdrFormat::Hlg),
            _ => None,
        };
        if let Some(b) = b
            && !base.contains(&b)
        {
            base.push(b);
        }
    }
    let sdr_base = dv.is_some_and(|(_, c)| c == 2) && base.is_empty();
    if sdr_base || (base.is_empty() && dv.is_none()) {
        return RangeInfo { is_hdr: false, plays: true, keep: None };
    }
    let dv_ok = dv.and_then(|(p, c)| dolby_profile(p, c)).is_some_and(|p| dv_profiles.contains(&p))
        && allowed(HdrFormat::DolbyVision);
    let base_ok = base.iter().any(|f| allowed(*f) || (*f == HdrFormat::Hdr10Plus && allowed(HdrFormat::Hdr10)));
    let has10 = base.iter().any(|f| matches!(f, HdrFormat::Hdr10 | HdrFormat::Hdr10Plus));
    let keep = if has10 && allowed(HdrFormat::Hdr10) {
        Some(HdrFormat::Hdr10)
    } else if base.contains(&HdrFormat::Hlg) && allowed(HdrFormat::Hlg) {
        Some(HdrFormat::Hlg)
    } else {
        None
    };
    RangeInfo { is_hdr: true, plays: dv_ok || base_ok, keep }
}

fn mode_covers_size(m: &super::device::VideoMode, w: u32, h: u32) -> bool {
    (w <= m.width && h <= m.height) || (w <= m.height && h <= m.width)
}

/// Problems with the picture itself that stop it being passed on, whatever the wrapping.
fn picture_problems(
    device: &PlaybackDevice,
    v: &VideoView,
    entry: Option<&VideoSupport>,
    range: &RangeInfo,
    max_h: u32,
) -> Vec<ReasonCode> {
    let mut out = Vec::new();
    if max_h > 0 && v.height > max_h {
        out.push(ReasonCode::VideoHeight);
    }
    if let Some(e) = entry {
        if e.max_bit_depth.is_some_and(|m| v.bit_depth > m) {
            out.push(ReasonCode::VideoDepth);
        }
        // A device that names the profiles it decodes gets only those. One that names none is taken to decode the
        // usual colour detail and no more.
        let other_profile = v.profile.as_ref().is_some_and(|p| !e.profiles.iter().any(|x| x == p));
        if (!e.profiles.is_empty() && other_profile) || (e.profiles.is_empty() && v.fine_colour) {
            out.push(ReasonCode::VideoProfile);
        }
        if let (Some(max), Some(l)) = (e.max_level, v.level)
            && l > max as i32
        {
            out.push(ReasonCode::VideoLevel);
        }
        if !e.modes.is_empty() {
            let size_ok: Vec<_> = e.modes.iter().filter(|m| mode_covers_size(m, v.width, v.height)).collect();
            if size_ok.is_empty() {
                if !out.contains(&ReasonCode::VideoHeight) {
                    out.push(ReasonCode::VideoHeight);
                }
            } else if let Some(fps) = v.fps
                && !size_ok.iter().any(|m| m.frames_per_second.is_none_or(|f| fps <= f as f64 + 0.01))
            {
                out.push(ReasonCode::VideoFramerate);
            }
        }
        if v.interlaced && !e.interlaced.unwrap_or(false) {
            out.push(ReasonCode::Interlaced);
        }
    }
    if let Some(d) = &device.display
        && let Some(h) = d.height
        && v.height > h
        && !out.contains(&ReasonCode::VideoHeight)
    {
        out.push(ReasonCode::VideoHeight);
    }
    if range.is_hdr && !range.plays {
        out.push(ReasonCode::VideoRange);
    }
    out
}

/// What the device does with a sound track as it is.
struct AudioCheck {
    /// Reasons it can't play as it is.
    problems: Vec<ReasonCode>,
    /// It can be passed on inside an HLS stream.
    copyable: bool,
}

fn check_audio(device: &PlaybackDevice, a: &AudioView) -> AudioCheck {
    let codec = canon_codec(&a.codec);
    let mut problems = Vec::new();
    match device.audio_support(codec) {
        Some(s) if s.plays() => {
            if s.max_channels.is_some_and(|m| a.channels > m) {
                problems.push(ReasonCode::AudioChannels);
            }
            if a.sample_rate.zip(s.max_sample_rate).is_some_and(|(r, m)| r > m)
                || a.bit_depth.zip(s.max_bit_depth).is_some_and(|(r, m)| r > m)
            {
                problems.push(ReasonCode::AudioFormat);
            }
        }
        _ => problems.push(ReasonCode::AudioCodec),
    }
    let copyable = problems.is_empty() && HLS_AUDIO.contains(&codec);
    AudioCheck { problems, copyable }
}

/// Whether a song is in the kind of file its codec comes in by itself, such as an MP3. A device that names the codec
/// plays that too, though it lists only the files that hold films. Ogg goes with Vorbis: a player may know Opus and
/// FLAC and still open no Ogg.
fn own_file(device: &PlaybackDevice, codec: &str, names: &[&str]) -> bool {
    let named = |c: &str| device.audio_support(c).is_some_and(AudioSupport::plays);
    names.iter().any(|file| match *file {
        "mp3" => matches!(codec, "mp3" | "mp2" | "mp1"),
        "aac" | "flac" | "ac3" | "eac3" | "dts" | "truehd" | "ape" | "tta" => codec == *file,
        "wav" | "w64" | "aiff" => codec.starts_with("pcm_"),
        "ogg" => named("vorbis"),
        "wv" => codec == "wavpack",
        "mpc" | "mpc8" => codec.starts_with("musepack"),
        "dsf" | "iff" => codec.starts_with("dsd_"),
        _ => false,
    })
}

/// Delivery options for the chosen subtitle: (direct play, HLS).
fn subtitle_delivery(
    device: &PlaybackDevice,
    sub: &SubtitleView,
    burn_asked: bool,
    keep_styling: bool,
) -> ((SubtitleDelivery, Option<String>), (SubtitleDelivery, Option<String>)) {
    let burn = (SubtitleDelivery::Burn, None);
    if burn_asked {
        return (burn.clone(), burn);
    }
    let codec = canon_codec(&sub.codec);
    let text = is_text_subtitle(codec);
    let styled_case = keep_styling && codec == "ass";
    let entry = device.subtitles.iter().find(|e| canon_codec(&e.format) == codec);
    let embedded_ok = entry.is_some_and(|e| e.embedded.unwrap_or(true) && (!styled_case || e.styled == Some(true)));
    let sidecar_entries = device.subtitles.iter().filter(|e| {
        let f = canon_codec(&e.format);
        e.sidecar.unwrap_or(true) && is_text_subtitle(f) && (!styled_case || (f == "ass" && e.styled == Some(true)))
    });
    let sidecar_format = sidecar_entries
        .clone()
        .find(|e| e.format == "webvtt")
        .or_else(|| sidecar_entries.clone().next())
        .map(|e| e.format.clone());
    let sidecar_ok = text && sidecar_format.is_some();
    let hls_ok = text && device.hls && !styled_case && device.subtitles.iter().any(|e| e.hls == Some(true));
    let direct = if embedded_ok {
        (SubtitleDelivery::Embedded, None)
    } else if sidecar_ok {
        (SubtitleDelivery::Sidecar, sidecar_format.clone())
    } else {
        burn.clone()
    };
    let hls = if hls_ok {
        (SubtitleDelivery::Hls, Some("webvtt".to_string()))
    } else if sidecar_ok {
        (SubtitleDelivery::Sidecar, sidecar_format)
    } else {
        burn
    };
    (direct, hls)
}

/// Chooses how a title plays. Pure: no file, no FFmpeg, no clock. Simplest first: direct, then remux (the picture is
/// copied), then transcode.
///
/// `info` is the probe of the file, `device` what the client says it can play (start from a preset and lay overrides over
/// it), `req` what the viewer and the owner asked for.
pub fn plan(info: &MediaInfo, device: &PlaybackDevice, req: &PlanRequest) -> Plan {
    let choice = req.choice.clone().cleaned();
    let device = narrowed(device, &choice);
    let mut src = Source::new(info, req.video_track);
    if req.song {
        src.video = None;
    }
    let src = src;

    // Tracks.
    let audio_cands: Vec<AudioCandidate> = src
        .audio
        .iter()
        .map(|a| AudioCandidate { language: a.language.clone(), default: a.default, commentary: a.commentary })
        .collect();
    let sub_cands: Vec<SubtitleCandidate> = src
        .subtitles
        .iter()
        .map(|s| SubtitleCandidate { language: s.language.clone(), forced: s.forced, sdh: s.sdh })
        .collect();
    let chosen = choose_tracks(&audio_cands, &sub_cands, &req.audio_language, &req.subtitle_language);
    let audio_ord = req.audio_track.map(|i| i as usize).filter(|i| *i < src.audio.len()).or(if src.audio.is_empty() {
        None
    } else {
        Some(chosen.audio)
    });
    let sub_ord = match req.subtitle {
        SubtitleWish::Off => None,
        SubtitleWish::Track(i) => Some(i as usize).filter(|i| *i < src.subtitles.len()),
        SubtitleWish::Auto => chosen.subtitle,
    };
    let audio = audio_ord.map(|i| &src.audio[i]);
    let sub = sub_ord.map(|i| &src.subtitles[i]);

    // Limits.
    let display_h = device.display.as_ref().and_then(|d| d.height).unwrap_or(0);
    let max_h = smallest(smallest(req.limits.max_height, choice.max_height), display_h);
    let conn = req.max_bitrate_kbps.filter(|k| *k <= 1_000_000).map(|k| k.max(64)).unwrap_or(0);
    let cap = smallest(smallest(conn, choice.max_kbps), req.limits.max_kbps);
    let remote_lim = if req.remote { req.remote_limits } else { Limits::default() };
    let total_cap = smallest(cap, remote_lim.max_kbps);
    let max_h_all = smallest(max_h, remote_lim.max_height);
    let src_kbps = src.bitrate_kbps;

    // Stream mode.
    let (mode, from) = choose_stream_mode(req.server_stream_mode, req.device_stream_mode, req.remote);
    let measured = req.measured_kbps.unwrap_or(0);

    let has_video = src.video.is_some();
    let entry = src.video.as_ref().and_then(|v| device.video_support(canon_codec(&v.codec)));
    let (fmts, dvs) = hdr_sets(&device, entry);
    let range = src.video.as_ref().map(|v| range_info(v, &fmts, &dvs, device.display.as_ref())).unwrap_or(RangeInfo {
        is_hdr: false,
        plays: true,
        keep: None,
    });

    // What stops the picture being passed on, whatever the wrapping.
    let mut picture: Vec<ReasonCode> = Vec::new();
    if let Some(v) = &src.video {
        picture = picture_problems(&device, v, entry, &range, max_h);
        if cap > 0 && src_kbps > cap {
            picture.push(ReasonCode::VideoBitrate);
        }
        if req.flatten_3d && v.stereo {
            picture.push(ReasonCode::Flatten3d);
        }
        let over_remote = req.remote
            && ((remote_lim.max_kbps > 0 && src_kbps > remote_lim.max_kbps)
                || (remote_lim.max_height > 0 && v.height > remote_lim.max_height));
        if over_remote {
            picture.push(ReasonCode::RemoteLimit);
        }
        if mode == StreamMode::Robust && !fits_robust(src_kbps, measured) {
            picture.push(ReasonCode::RobustStream);
        }
    }

    let audio_check = audio.map(|a| check_audio(&device, a));
    let mut direct: Vec<ReasonCode> = Vec::new();
    if !has_video && !req.song {
        direct.push(ReasonCode::NoVideo);
    }
    if req.force_transcode {
        direct.push(ReasonCode::Forced);
    }
    if !req.allow_direct {
        direct.push(ReasonCode::DirectPlayOff);
    }
    // Container, with the codecs it holds.
    let names = src.container_names();
    let container_ok = device.containers.iter().filter(|c| container_matches(&c.name, &names)).any(|c| {
        let v_ok = src.video.as_ref().is_none_or(|v| {
            c.video_codecs.as_ref().is_none_or(|l| l.iter().any(|x| canon_codec(x) == canon_codec(&v.codec)))
        });
        let a_ok = audio.is_none_or(|a| {
            c.audio_codecs.as_ref().is_none_or(|l| l.iter().any(|x| canon_codec(x) == canon_codec(&a.codec)))
        });
        v_ok && a_ok
    });
    let own_file = || req.song && audio.is_some_and(|a| own_file(&device, canon_codec(&a.codec), &names));
    if !container_ok && !own_file() {
        direct.push(ReasonCode::Container);
    }
    if let Some(v) = &src.video {
        match entry {
            None => direct.push(ReasonCode::VideoCodec),
            Some(e) => {
                if !e.codec_tags.is_empty() && !e.codec_tags.contains(&v.tag) {
                    direct.push(ReasonCode::VideoTag);
                }
            }
        }
    }
    direct.extend(picture.iter().copied());
    if let Some(c) = &audio_check {
        direct.extend(c.problems.iter().copied());
    }
    if audio_ord.is_some_and(|i| i != 0) && !device.switch_audio {
        direct.push(ReasonCode::AudioTrack);
    }
    if req.file_parts > 1 {
        direct.push(ReasonCode::SplitFile);
    }
    if req.video_track != 0 {
        direct.push(ReasonCode::VideoTrack);
    }

    // Subtitles: how each way of playing could show the chosen track.
    let (direct_sub, hls_sub) = match sub {
        Some(s) => subtitle_delivery(&device, s, req.burn_subtitle, req.keep_styling),
        None => ((SubtitleDelivery::None, None), (SubtitleDelivery::None, None)),
    };
    if direct_sub.0 == SubtitleDelivery::Burn {
        direct.push(ReasonCode::Subtitle);
    }
    if req.burn_subtitle && sub.is_some() {
        direct.push(ReasonCode::BurnSubtitle);
    }

    // The method.
    let mut reasons = direct;
    let (method, subtitle) = if reasons.is_empty() {
        (Method::Direct, direct_sub)
    } else {
        let hls_video_ok = device.hls
            && entry.is_some()
            && src.video.as_ref().is_some_and(|v| HLS_VIDEO.contains(&canon_codec(&v.codec)));
        if has_video && !device.hls {
            reasons.push(ReasonCode::RemuxUnavailable);
        } else if has_video && !hls_video_ok {
            reasons.push(ReasonCode::HlsVideoCodec);
        }
        let transcode = !has_video
            || req.force_transcode
            || hls_sub.0 == SubtitleDelivery::Burn
            || !picture.is_empty()
            || !device.hls
            || !hls_video_ok;
        (if transcode { Method::Transcode } else { Method::Remux }, hls_sub)
    };

    // The sound.
    let surround =
        device.surround && device.audio_support(CONVERTED_SOUND).is_none_or(|a| a.max_channels.is_none_or(|m| m >= 6));
    let out_channels = audio.map_or(2, |a| if a.channels > 2 && surround { 6 } else { 2 });
    let copy_audio = match method {
        Method::Direct => true,
        Method::Remux => audio_check.as_ref().is_none_or(|c| c.copyable),
        Method::Transcode => has_video && audio_check.as_ref().is_none_or(|c| c.copyable),
    };
    let default_audio_kbps = match req.audio_kbps {
        _ if out_channels > 2 => 384,
        0 => 192,
        own => own,
    };
    let mut video_kbps_cap = None;
    let mut audio_kbps = if choice.audio_kbps > 0 { choice.audio_kbps } else { default_audio_kbps };
    if total_cap > 0 {
        let (v, a) = split_total_kbps(total_cap, choice.audio_kbps, default_audio_kbps);
        video_kbps_cap = Some(v);
        audio_kbps = a;
    }
    let audio_plan = audio.map(|a| {
        if copy_audio {
            AudioPlan {
                action: AudioAction::Copy,
                source_codec: a.codec.clone(),
                codec: a.codec.clone(),
                channels: a.channels,
                bitrate_kbps: None,
            }
        } else {
            AudioPlan {
                action: AudioAction::Convert,
                source_codec: a.codec.clone(),
                codec: CONVERTED_SOUND.to_string(),
                channels: out_channels,
                bitrate_kbps: Some(audio_kbps),
            }
        }
    });

    // The picture.
    let video_plan = src.video.as_ref().map(|v| {
        let track = TrackRef { ordinal: v.position, stream_index: v.stream_index };
        if method != Method::Transcode {
            return VideoPlan { action: VideoAction::Copy, track, source_codec: v.codec.clone(), target: None };
        }
        let hevc_ok =
            device.hls && device.video_support("hevc").is_some_and(|e| e.max_bit_depth.is_none_or(|d| d >= 10));
        let keep = if hevc_ok && choice.video_codec.is_empty() { range.keep } else { None };
        let codec = if keep.is_some() {
            "hevc"
        } else {
            CONVERT_VIDEO.iter().copied().find(|c| device.video_support(c).is_some()).unwrap_or("h264")
        };
        let (width, height) = if max_h_all > 0 && size_class(v.width, v.height) > max_h_all {
            let h = fit_height(max_h_all, v.width, v.height);
            let w =
                if v.height > 0 { ((v.width as u64 * h as u64 / v.height as u64) as u32 / 2 * 2).max(2) } else { 0 };
            (Some(w).filter(|w| *w > 0), Some(h))
        } else {
            (None, None)
        };
        VideoPlan {
            action: VideoAction::Convert,
            track,
            source_codec: v.codec.clone(),
            target: Some(VideoTarget {
                codec: codec.to_string(),
                width,
                height,
                bitrate_kbps: video_kbps_cap,
                bit_depth: if keep.is_some() { 10 } else { 8 },
                tone_map: range.is_hdr && keep.is_none(),
                hdr: keep,
            }),
        }
    });

    // Streaming.
    let robust = mode == StreamMode::Robust && has_video;
    let ladder = if robust && method == Method::Transcode {
        let h = src.video.as_ref().map_or(0, |v| v.height);
        Some(robust_ladder(h, max_h_all, total_cap, measured))
    } else {
        None
    };
    let streaming_words = if robust {
        Some(explain_streaming(mode, from, ladder.as_ref().map_or(&[][..], |l| &l.rungs[..]), measured))
    } else {
        None
    };
    let stream = StreamPlan {
        mode,
        from,
        segment_sec: if mode == StreamMode::Robust { ROBUST_SEGMENT_SEC } else { STANDARD_SEGMENT_SEC },
        ladder,
        hints: hints(mode),
    };

    // Position.
    let resume = req.saved.as_ref().map_or(0, |p| resume_point(req.resume_kind, p));
    let position_ms = req.position_ms.unwrap_or(resume);

    let explanation = explain(&ExplainInput {
        method,
        reasons: &reasons,
        src: &src,
        audio,
        audio_action: audio_plan.as_ref().map(|a| a.action),
        out_channels: audio_plan.as_ref().map_or(out_channels, |a| a.channels),
        tone_map: video_plan.as_ref().and_then(|v| v.target.as_ref()).is_some_and(|t| t.tone_map),
        subtitle: subtitle.0,
        streaming: streaming_words,
    });
    let _ = src.duration_ms;

    Plan {
        method,
        reasons: reasons.into_iter().map(PlanReason::new).collect(),
        video: video_plan,
        audio: audio_plan,
        audio_track: audio_ord.map(|i| TrackRef { ordinal: i as u32, stream_index: src.audio[i].stream_index }),
        subtitle_track: sub_ord.map(|i| TrackRef { ordinal: i as u32, stream_index: src.subtitles[i].stream_index }),
        subtitle: SubtitlePlan { delivery: subtitle.0, format: subtitle.1 },
        fmp4: method != Method::Direct,
        max_total_kbps: Some(total_cap).filter(|c| *c > 0),
        stream,
        position_ms,
        resume_ms: resume,
        explanation,
    }
}
