// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What one conversion is: [`Spec`] and the small types it holds.

use super::mix::Second;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use wms_guard::Checked;
use wms_media::{concat_input, file_input, parts_input, served_input};

use crate::plan::{AudioAction, Method, Plan, VideoAction};

/// How FFmpeg is to open an input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    /// A local file, as one of the library's formats.
    File,
    /// An ffconcat list of a disc's subfiles.
    ConcatList,
    /// An ffconcat list of the parts of a film stored in several files.
    Parts,
    /// An ffconcat list of addresses the server answers on this computer.
    Served,
}

/// One input of a conversion. Only a [`Checked`] one can be made, so FFmpeg never opens what the encryption guard
/// has not looked at.
#[derive(Debug, Clone)]
pub struct Input {
    checked: Checked,
    kind: InputKind,
}

impl Input {
    /// A local file or disc folder the guard passed.
    pub fn file(checked: Checked) -> Input {
        Input { checked, kind: InputKind::File }
    }

    /// An ffconcat list the guard passed (a disc's subfiles).
    pub fn concat(checked: Checked) -> Input {
        Input { checked, kind: InputKind::ConcatList }
    }

    /// An ffconcat list of the parts of one film; the parts were each checked, and so was the list.
    pub fn parts(checked: Checked) -> Input {
        Input { checked, kind: InputKind::Parts }
    }

    /// An ffconcat list of the server's own addresses, which hand on only what the guard passed.
    pub fn served(checked: Checked) -> Input {
        Input { checked, kind: InputKind::Served }
    }

    /// The path that was checked.
    pub fn path(&self) -> &Path {
        self.checked.as_path()
    }

    /// The one file FFmpeg reads it from; None when it reads several, or the server's own answers.
    pub fn single_file(&self) -> Option<&Path> {
        (self.kind == InputKind::File).then(|| self.checked.as_path())
    }

    /// The options that open it, ending in `-i` and the input.
    pub fn args(&self) -> Vec<OsString> {
        match self.kind {
            InputKind::File => file_input(self.checked.as_path()),
            InputKind::ConcatList => concat_input(self.checked.as_path()),
            InputKind::Parts => parts_input(self.checked.as_path()),
            InputKind::Served => served_input(self.checked.as_path()),
        }
    }
}

/// What happens to the sound.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioSpec {
    /// Which input holds it; 0 is the same one as the picture. With a second input every input seeks, and the
    /// duration limits the output.
    pub input: usize,
    /// FFmpeg's audio stream index within that input (`a:N`).
    pub index: u32,
    /// Channels wanted; 0 means keep (stereo, up to 6 otherwise).
    pub channels: u32,
    /// Extra `-af` chain placed before the output's own.
    pub filter: Option<String>,
    /// The sound goes through unchanged (with a copied picture).
    pub copy: bool,
    /// Sound that goes through unchanged is AAC.
    pub aac: bool,
}

impl AudioSpec {
    /// Converted AAC from the first input's track `index`, 5.1 kept when the source has it.
    pub fn new(index: u32) -> AudioSpec {
        AudioSpec { input: 0, index, channels: 0, filter: None, copy: false, aac: false }
    }
}

/// Which HDR range is mapped to an ordinary picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HdrRange {
    /// HDR10 and the like (PQ).
    Pq,
    /// Hybrid log gamma.
    Hlg,
}

/// A subtitle drawn into the picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Burn {
    /// Subtitle stream number in the source (`s:N`).
    pub index: u32,
    /// Text (SubRip, ASS), drawn by the subtitles filter; otherwise pictures, drawn by overlay.
    pub text: bool,
    /// What is burned in is this file beside the video, not a stream of it.
    pub file: Option<PathBuf>,
}

/// A stretch of an input's clock that the stream leaves out: whatever the input holds there is decoded and thrown
/// away. This is the only way to end a stretch of video on any frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hole {
    /// Where it lies on the stream's own timeline, seconds.
    pub at: f64,
    /// How much of the input's clock it takes up.
    pub length: f64,
}

/// A WebVTT subtitle track of a stream, listed in its master playlist.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rendition {
    /// Subtitle stream number in the source (`s:N`).
    pub stream: u32,
    /// It isn't in the source: this subtitle file beside it, in `format`.
    pub file: Option<PathBuf>,
    /// The format of `file`.
    pub format: String,
    /// The name shown.
    pub name: String,
    /// Language code.
    pub language: String,
    /// Chosen unless the viewer says otherwise.
    pub default: bool,
    /// Forced track.
    pub forced: bool,
}

/// The single stream a master playlist points at.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Variant {
    /// Bitrate announced, kbit/s; 0 means not known (8000 is announced).
    pub bandwidth_kbps: u32,
    /// RFC 6381 codecs; empty when not known for sure.
    pub codecs: String,
    /// Width, 0 when not known.
    pub width: u32,
    /// Height, 0 when not known.
    pub height: u32,
    /// `SDR`, `PQ` or `HLG`; empty for SDR.
    pub range: String,
    /// WebVTT renditions.
    pub subtitles: Vec<Rendition>,
}

/// The quality profile from the owner's settings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Quality {
    /// Hardware encoders the owner allows, in order of preference.
    pub hw: Vec<String>,
    /// The libx264 preset (`ultrafast` to `placebo`); None means `veryfast`.
    pub preset: Option<String>,
    /// Constant quality; 0 means 21.
    pub crf: u32,
    /// Bitrate cap, such as `8M`.
    pub max_rate: Option<String>,
    /// Sound bitrate, such as `192k`.
    pub audio_rate: Option<String>,
    /// A hard cap is in force (the encoder was told in its own way); stereo sound at the capped rate.
    pub capped: bool,
    /// Expert mode: replaces the encoder's options entirely.
    pub video_args: Vec<String>,
    /// Expert mode: extra output options before the HLS muxer's.
    pub output_args: Vec<String>,
}

/// The most seconds in a piece of a picture converted while it is watched. A jump waits for one whole piece to be
/// encoded, so pieces of 2 seconds show the picture about twice as soon as pieces of 4.
pub const CONVERTED_SEGMENT_SEC: f64 = 2.0;

/// Describes one conversion.
#[derive(Debug, Clone)]
pub struct Spec {
    /// The session's name. See [`super::session_dir_name`] for what a name may be.
    pub id: String,
    /// What this stream plays, so that someone holding its address can be checked against their limits.
    pub item_id: i64,
    /// The session this stream logs under when it is part of something bigger; None means its own.
    pub log_session: Option<String>,
    /// The inputs; the first holds the picture.
    pub inputs: Vec<Input>,
    /// Total seconds.
    pub duration: f64,
    /// Extra `-vf` chain (deinterlacing and the like) before the size is set.
    pub video_filter: Option<String>,
    /// The picture is HDR of this range and is mapped to an ordinary one once brought to its final size.
    pub tone_map: Option<HdrRange>,
    /// The sound; None means none.
    pub audio: Option<AudioSpec>,
    /// FFmpeg's index among the picture streams (`v:N`); cover art can come first.
    pub video_index: u32,
    /// A file with sound only, in a video library.
    pub no_video: bool,
    /// The subtitle drawn into the picture.
    pub burn: Option<Burn>,
    /// Segment length in seconds; 0 or less means the default (4, or 2 for low latency).
    pub segment_sec: f64,
    /// The most lines out; None means the source's.
    pub max_height: Option<u32>,
    /// The picture's rate cap, such as `8M`; None means quality mode.
    pub video_bitrate: Option<String>,
    /// The shorter side of the source picture when known; with `max_height` it says how big the output is, which
    /// decides the number of threads.
    pub height: Option<u32>,
    /// The longer side of the source picture, when known.
    pub width: Option<u32>,
    /// The source's pictures in a second, when known.
    pub frame_rate: Option<(u32, u32)>,
    /// Pictures in a second to convert, when that is fewer than the source has. None converts them all.
    pub keep_rate: Option<(u32, u32)>,
    /// The source picture's codec (as FFprobe names it); empty when not known, which decodes on the processor.
    pub video_codec: String,
    /// The source picture's pixel format; empty when not known.
    pub pix_fmt: String,
    /// What a converted picture becomes: `h264`, or `hevc` when HDR is kept.
    pub target_codec: String,
    /// The owner's quality profile.
    pub quality: Quality,
    /// Menus: tiny segments, zero latency.
    pub low_latency: bool,
    /// Remux: the picture goes through unchanged.
    pub copy_video: bool,
    /// The MP4 sample tag of a copied picture (`hvc1` for HEVC, which Apple players need).
    pub video_tag: Option<String>,
    /// Serves FFmpeg's own playlist, which grows while it runs (see [`super::Sessions::growing_playlist`]).
    pub growing: bool,
    /// Where a growing stream starts, seconds.
    pub start_sec: f64,
    /// How the stream is described in its master playlist.
    pub variant: Option<Variant>,
    /// Overrides the libx264 preset.
    pub preset: Option<String>,
    /// How far (seconds) before where it should start FFmpeg begins reading, for inputs with no index.
    pub seek_margin: f64,
    /// Stretches of the input's clock left out.
    pub holes: Vec<Hole>,
    /// The ladder a robust stream's rung belongs to: FFmpeg runs for one rung of a group at a time, and a viewer who
    /// leaves leaves them all.
    pub group: Option<String>,
    /// Pad the picture (and sound) to the duration by repeating the last frame.
    pub hold_last_frame: bool,
    /// The player's playback rate when it asked for the stream; 0 means 1x.
    pub rate: f64,
    /// The stream is a stretch of a longer input that starts this many seconds into it, and FFmpeg stops at
    /// `duration`. None plays the input from its start.
    pub stretch: Option<f64>,
    /// Every keyframe carries the picture's headers, so its size may change part way through.
    pub inline_headers: bool,
    /// A second sound and picture over the first, each from an input of its own.
    pub second: Second,
}

impl Spec {
    /// A conversion of `input` that lasts `duration` seconds, with everything else at its default.
    pub fn new(id: impl Into<String>, input: Input, duration: f64) -> Spec {
        Spec {
            id: id.into(),
            item_id: 0,
            log_session: None,
            inputs: vec![input],
            duration,
            video_filter: None,
            tone_map: None,
            audio: Some(AudioSpec::new(0)),
            video_index: 0,
            no_video: false,
            burn: None,
            segment_sec: 0.0,
            max_height: None,
            video_bitrate: None,
            height: None,
            width: None,
            frame_rate: None,
            keep_rate: None,
            video_codec: String::new(),
            pix_fmt: String::new(),
            target_codec: "h264".to_string(),
            quality: Quality::default(),
            low_latency: false,
            copy_video: false,
            video_tag: None,
            growing: false,
            start_sec: 0.0,
            variant: None,
            preset: None,
            seek_margin: 0.0,
            holes: Vec::new(),
            group: None,
            hold_last_frame: false,
            rate: 0.0,
            stretch: None,
            inline_headers: false,
            second: Second::default(),
        }
    }

    /// A conversion as the plan decided it: copy or convert the picture and the sound, the size, the rate cap, the
    /// tone map, the track, the segment length. A remux is a growing stream. `range` says which HDR the tone map is
    /// for; the burned subtitle (the plan says only that there is one) is put in with `burn`.
    pub fn from_plan(id: impl Into<String>, input: Input, duration: f64, plan: &Plan, range: HdrRange) -> Spec {
        let mut s = Spec::new(id, input, duration);
        s.segment_sec = f64::from(plan.stream.segment_sec);
        match &plan.video {
            None => s.no_video = true,
            Some(v) => {
                s.video_index = v.track.ordinal;
                s.copy_video = v.action == VideoAction::Copy;
                if s.copy_video && v.source_codec == "hevc" {
                    s.video_tag = Some("hvc1".to_string());
                }
                if let Some(t) = &v.target {
                    s.target_codec = t.codec.clone();
                    s.max_height = t.height;
                    s.video_bitrate = t.bitrate_kbps.map(|k| format!("{k}k"));
                    if t.tone_map {
                        s.tone_map = Some(range);
                    }
                }
            }
        }
        s.audio = match (&plan.audio, plan.audio_track) {
            (Some(a), Some(t)) => {
                let mut au = AudioSpec::new(t.ordinal);
                au.copy = a.action == AudioAction::Copy && s.copy_video;
                au.aac = au.copy && a.codec.eq_ignore_ascii_case("aac");
                au.channels = a.channels;
                if let Some(k) = a.bitrate_kbps {
                    s.quality.audio_rate = Some(format!("{k}k"));
                }
                Some(au)
            }
            _ => None,
        };
        s.growing = plan.method == Method::Remux;
        s.quality.capped = plan.max_total_kbps.is_some();
        s.start_sec = if s.growing { plan.position_ms as f64 / 1000.0 } else { 0.0 };
        // A picture made while it is watched goes in short pieces: after a jump, nothing shows until the first is whole.
        if !s.growing && !s.no_video && !s.copy_video {
            s.segment_sec = s.segment_sec.min(CONVERTED_SEGMENT_SEC);
        }
        s
    }

    /// Draws a subtitle into the picture.
    #[must_use]
    pub fn with_burn(mut self, burn: Burn) -> Spec {
        self.burn = Some(burn);
        self
    }

    /// The segment length, with the default for 0.
    pub fn segment_len(&self) -> f64 {
        if self.segment_sec > 0.0 {
            self.segment_sec
        } else if self.low_latency {
            2.0
        } else {
            4.0
        }
    }

    /// Pixels to convert for a second of the picture, when its size and rate are known.
    pub fn pixels(&self) -> Option<f64> {
        let (w, h, (n, d)) = (f64::from(self.width?), f64::from(self.height?), self.frame_rate?);
        let shrunk = f64::from(self.out_height()) / h.max(1.0);
        Some(w * h * shrunk.min(1.0).powi(2) * f64::from(n) / f64::from(d.max(1)))
    }

    /// Takes the size and the rate of the source picture from what its probe says.
    pub fn sized_as(&mut self, facts: &wms_media::VideoFacts) {
        self.height = Some(facts.height);
        self.width = Some(facts.width);
        // An old probe may have kept the ticks of the file's clock for its rate; FFmpeg takes such a file at 60.
        self.frame_rate = facts.frame_rate.map(|(n, d)| if n / d.max(1) > 1000 { (60, 1) } else { (n, d) });
        self.pix_fmt = facts.pixel_format.clone().unwrap_or_default();
    }

    /// The lines of the picture that comes out: the source's, or less when capped.
    pub fn out_height(&self) -> u32 {
        let h = self.height.unwrap_or(0);
        match self.max_height {
            Some(m) if m > 0 && (h == 0 || m < h) => m,
            _ => h,
        }
    }

    /// The picture's hard bitrate limit when one is in force (`quality.capped`): the encoder is told it in the way it really
    /// obeys (see [`super::EncoderSelector`]), and the command line adds no `-maxrate` of its own.
    pub fn cap_rate(&self) -> Option<String> {
        self.video_bitrate.clone().filter(|r| self.quality.capped && !r.is_empty())
    }

    /// The first input's path, for subtitles read from the file itself.
    pub fn source(&self) -> &Path {
        self.inputs.first().map_or(Path::new(""), Input::path)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use wms_media::{AudioFacts, MediaInfo, StreamInfo, StreamKind, VideoFacts};

    use super::*;
    use crate::plan::{Limits, PlanRequest, SubtitleWish, plan, web_browser};

    fn stream(index: u32, kind: StreamKind, codec: &str) -> StreamInfo {
        StreamInfo {
            index,
            kind,
            codec: codec.to_string(),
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
            video: None,
            audio: None,
            filename: None,
        }
    }

    /// "The Paper Lantern (2011)" in Matroska: 1080p H.264 and stereo AAC.
    fn mkv() -> MediaInfo {
        let mut v = stream(0, StreamKind::Video, "h264");
        v.video = Some(VideoFacts {
            width: 1920,
            height: 1080,
            bit_depth: Some(8),
            frame_rate: Some((24, 1)),
            ..VideoFacts::default()
        });
        let mut a = stream(1, StreamKind::Audio, "aac");
        a.audio = Some(AudioFacts { channels: 2, ..AudioFacts::default() });
        MediaInfo {
            container: "matroska,webm".into(),
            bitrate: Some(8_000_000),
            streams: vec![v, a],
            ..MediaInfo::default()
        }
    }

    fn input() -> Input {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("in.mkv");
        std::fs::write(&p, b"x").unwrap();
        Input::file(wms_guard::check(&p, None).unwrap())
    }

    /// The plan's decision becomes the conversion: a remux copies and grows, a conversion scales and caps the rate.
    #[test]
    fn a_spec_follows_the_plan() {
        let req = PlanRequest { subtitle: SubtitleWish::Off, ..PlanRequest::default() };
        let remux = plan(&mkv(), &web_browser(), &req);
        let s = Spec::from_plan("v-a", input(), 60.0, &remux, HdrRange::Pq);
        assert!(s.copy_video && s.growing && !s.no_video && s.tone_map.is_none());
        assert_eq!(s.segment_len(), f64::from(remux.stream.segment_sec));
        assert!(s.audio.as_ref().is_some_and(|a| a.index == 0));

        let capped = PlanRequest { limits: Limits { max_height: 480, ..Limits::default() }, ..req };
        let convert = plan(&mkv(), &web_browser(), &capped);
        let s = Spec::from_plan("v-b", input(), 60.0, &convert, HdrRange::Pq);
        assert!(!s.copy_video && !s.growing, "{convert:?}");
        assert_eq!(s.max_height, Some(480));
        assert_eq!(s.target_codec, "h264");
        assert!(s.segment_len() > 0.0 && s.out_height() == 480.min(s.height.unwrap_or(480)));
        assert_eq!(s.segment_len(), CONVERTED_SEGMENT_SEC, "a converted picture goes in short pieces");
    }

    #[test]
    fn segment_defaults() {
        let mut s = Spec::new("v-a", input(), 60.0);
        assert_eq!(s.segment_len(), 4.0);
        s.low_latency = true;
        assert_eq!(s.segment_len(), 2.0);
        s.height = Some(2160);
        s.max_height = Some(720);
        assert_eq!(s.out_height(), 720);
        s.max_height = Some(4000);
        assert_eq!(s.out_height(), 2160);
    }
}
