// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A file as the planner sees it, read from a probe ([`wms_media::MediaInfo`]). A probe may be of anything, and a title
//! comes from the file, so titles are treated as hostile: control characters go and the length is limited, and they only
//! ever reach FFmpeg as separate arguments.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use wms_media::{Hdr, MediaInfo, PictureRange, Stereo3d, StreamInfo, StreamKind, dynamic_range_name, picture_range};

use crate::plan::{language_name, normalize_language};

/// A file as the planner sees it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    /// Where it is.
    pub path: PathBuf,
    /// Lower case, no dot.
    pub ext: String,
    /// Length in seconds.
    pub duration: f64,
    /// Size in bytes.
    pub size: i64,
    /// The whole file's average, in kilobits a second.
    pub kbps: i64,
    /// Real picture streams.
    pub video: Vec<VideoStream>,
    /// Cover art.
    pub covers: Vec<Picture>,
    /// Sound tracks.
    pub audio: Vec<AudioStream>,
    /// Subtitle tracks inside the file.
    pub subs: Vec<SubStream>,
    /// Files carried inside the file.
    pub attachments: Vec<Attachment>,
    /// Data and anything else that isn't watched or heard.
    pub other: Vec<OtherStream>,
    /// How many chapters.
    pub chapters: usize,
    /// Subtitle files beside the video.
    pub sidecars: Vec<Sidecar>,
    /// The language the film was made in, when something says so (a short code).
    pub original: String,
}

/// How a 3D picture is packed in one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Packing {
    /// Left and right side by side.
    Sbs,
    /// One above the other.
    Tab,
}

/// A real picture stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoStream {
    /// The stream's number in the file.
    pub index: u32,
    /// FFmpeg's codec name.
    pub codec: String,
    /// FFmpeg's profile name.
    pub profile: String,
    /// The codec tag.
    pub tag: String,
    /// The pixel format.
    pub pix_fmt: String,
    /// As shown (turned by the rotation).
    pub width: u32,
    /// As shown.
    pub height: u32,
    /// How wide one of its pixels is for its height, as shown; 1 for square ones.
    pub pixel: f64,
    /// Bits per sample.
    pub depth: u32,
    /// The range class.
    pub range: PictureRange,
    /// "HDR10+", "Dolby Vision profile 8.1", or empty.
    pub dynamic: String,
    /// Has a Dolby Vision record.
    pub dv: bool,
    /// The Dolby Vision profile.
    pub dv_profile: u32,
    /// Stored as interlaced fields.
    pub interlaced: bool,
    /// A 3D picture packed in one frame.
    pub stereo: Option<Packing>,
    /// A second eye stored in a way a conversion would lose.
    pub mvc: bool,
    /// A variable frame rate.
    pub variable: bool,
    /// Frames a second.
    pub fps: f64,
    /// Kilobits a second, 0 when not known.
    pub kbps: i64,
    /// Marked default.
    pub default: bool,
    /// Its language, a short code or empty.
    pub language: String,
    /// Its title, cleaned.
    pub title: String,
    /// Closed captions inside the picture.
    pub captions: bool,
    /// The mastering display, as x265 asks for it, or empty.
    pub mastering: String,
    /// The content light level, or empty.
    pub content_light: String,
}

/// Cover art: a still stored as a video stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    /// The stream's number.
    pub index: u32,
    /// Its codec.
    pub codec: String,
    /// Its title.
    pub title: String,
    /// Its file name, in a file that attaches it.
    pub name: String,
    /// Its place among the video streams of the file, for pulling it out.
    pub number: u32,
}

/// One sound track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioStream {
    /// The stream's number.
    pub index: u32,
    /// Its codec.
    pub codec: String,
    /// FFmpeg's profile name.
    pub profile: String,
    /// The channels.
    pub channels: u32,
    /// Its language, a short code or empty when untagged.
    pub language: String,
    /// Its title, cleaned.
    pub title: String,
    /// Marked default.
    pub default: bool,
    /// A commentary.
    pub commentary: bool,
    /// An audio description.
    pub description: bool,
    /// Marked the original language.
    pub original: bool,
    /// TrueHD, DTS-HD MA, FLAC, PCM and so on.
    pub lossless: bool,
    /// Atmos or DTS:X.
    pub objects: bool,
    /// Kilobits a second, 0 when not known.
    pub kbps: i64,
}

/// One subtitle track inside the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubStream {
    /// The stream's number.
    pub index: u32,
    /// Its codec.
    pub codec: String,
    /// Its language, a short code or empty.
    pub language: String,
    /// Its title, cleaned.
    pub title: String,
    /// Marked default.
    pub default: bool,
    /// Only foreign dialogue.
    pub forced: bool,
    /// For people who can't hear.
    pub sdh: bool,
    /// Text rather than pictures.
    pub text: bool,
}

/// A file carried inside the file: usually a font for styled subtitles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    /// The stream's number.
    pub index: u32,
    /// Its name.
    pub name: String,
}

/// A stream that isn't picture, sound or subtitles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OtherStream {
    /// The stream's number.
    pub index: u32,
    /// "data" and so on.
    pub kind: String,
    /// Its codec.
    pub codec: String,
}

/// A subtitle file beside the video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sidecar {
    /// Where it is.
    pub path: PathBuf,
    /// Its format (`subrip`, `ass`, `ssa`, `webvtt`, or a picture format).
    pub codec: String,
    /// Its language, a short code or empty.
    pub language: String,
    /// Forced.
    pub forced: bool,
    /// For people who can't hear.
    pub sdh: bool,
    /// Text rather than pictures.
    pub text: bool,
}

#[allow(clippy::unwrap_used)]
static COMMENTARY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bcomment(ary|aries|aire)?\b|\bdirector'?s? (track|audio)\b").unwrap());
#[allow(clippy::unwrap_used)]
static DESCRIPTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(audio descri\w*|descriptive|described video|video description|dvs)\b|(?-i:\bAD\b)").unwrap()
});
#[allow(clippy::unwrap_used)]
static SDH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(sdh|hoh|hearing|deaf|closed captions?|cc)\b").unwrap());
#[allow(clippy::unwrap_used)]
static FORCED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(forced|foreign|signs?( and| &)? songs?)\b").unwrap());

const TEXT_SUBTITLES: [&str; 17] = [
    "subrip",
    "srt",
    "ass",
    "ssa",
    "webvtt",
    "mov_text",
    "text",
    "microdvd",
    "subviewer",
    "subviewer1",
    "sami",
    "realtext",
    "stl",
    "jacosub",
    "vplayer",
    "pjs",
    "mpl2",
];

/// Whether a subtitle codec is text.
pub fn is_text_subtitle(codec: &str) -> bool {
    TEXT_SUBTITLES.contains(&codec)
}

/// Lossless sound, which a person may want to shrink.
pub fn is_lossless(codec: &str, profile: &str) -> bool {
    match codec {
        "truehd" | "mlp" | "flac" | "alac" | "wavpack" | "tta" | "ape" | "shorten" => true,
        "dts" => profile.contains("HD MA") || profile.contains("DTS-HD MA"),
        c => c.starts_with("pcm_"),
    }
}

/// Keeps a track's title to something that can go on a command line and in a sentence: no control characters, at most
/// 200 bytes.
pub fn clean_title(t: &str) -> String {
    let mut s: String = t.chars().filter(|c| !c.is_control()).collect();
    if s.len() > 200 {
        let mut end = 200;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
    s.trim().to_string()
}

/// A language tag as a short code; empty for "und", "unk", "zxx", "mis", "mul" and nothing.
pub fn language_of(tag: &str) -> String {
    let n = normalize_language(tag);
    if matches!(n.as_str(), "und" | "unk" | "zxx" | "mis" | "mul") { String::new() } else { n }
}

fn still_codec(codec: &str) -> bool {
    matches!(codec, "mjpeg" | "png" | "bmp" | "webp")
}

fn kbps(bits: Option<i64>) -> i64 {
    bits.unwrap_or(0) / 1000
}

fn packing(s: Option<Stereo3d>) -> Option<Packing> {
    match s {
        Some(Stereo3d::SideBySide) => Some(Packing::Sbs),
        Some(Stereo3d::TopBottom) => Some(Packing::Tab),
        _ => None,
    }
}

impl Source {
    /// Reads what a probe found.
    pub fn inspect(path: &Path, info: &MediaInfo) -> Source {
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let mut s = Source {
            path: path.to_path_buf(),
            ext,
            duration: info.duration_ms.map_or(0.0, |ms| ms as f64 / 1000.0),
            size: info.size.unwrap_or(0),
            kbps: kbps(info.bitrate),
            chapters: info.chapters.len(),
            ..Source::default()
        };
        let real_pictures = info
            .streams
            .iter()
            .filter(|st| {
                st.kind == StreamKind::Video && !still_codec(&st.codec) && !st.video.as_ref().is_some_and(|v| v.still)
            })
            .count();
        let mut video_seen = 0u32;
        for st in &info.streams {
            let lang = st.language.as_deref().map(language_of).unwrap_or_default();
            let title = clean_title(st.title.as_deref().unwrap_or(""));
            match st.kind {
                StreamKind::Video => {
                    video_seen += 1;
                    let still = st.video.as_ref().is_some_and(|v| v.still);
                    // A still with no flag on it, as an MKV written by FFmpeg holds a cover. Beside a real picture it can
                    // only be a cover; alone, it's a film in Motion JPEG.
                    if still || (still_codec(&st.codec) && real_pictures > 0) {
                        s.covers.push(Picture {
                            index: st.index,
                            codec: st.codec.clone(),
                            title: title.clone(),
                            name: st.filename.as_deref().map(clean_title).unwrap_or_default(),
                            number: video_seen - 1,
                        });
                        continue;
                    }
                    s.video.push(video_stream(st, lang, title));
                }
                StreamKind::Audio => s.audio.push(audio_stream(st, lang, title)),
                StreamKind::Subtitle => s.subs.push(SubStream {
                    index: st.index,
                    codec: st.codec.clone(),
                    language: lang,
                    default: st.default,
                    forced: st.forced || FORCED.is_match(&title),
                    sdh: st.accessibility || SDH.is_match(&title),
                    text: is_text_subtitle(&st.codec),
                    title,
                }),
                StreamKind::Attachment => {
                    s.attachments.push(Attachment { index: st.index, name: st.filename.clone().unwrap_or_default() })
                }
                StreamKind::Data => {
                    s.other.push(OtherStream { index: st.index, kind: "data".into(), codec: st.codec.clone() })
                }
            }
        }
        s
    }

    /// Lists the subtitle files beside the video.
    pub fn add_sidecars(&mut self, found: impl IntoIterator<Item = Sidecar>) {
        for mut f in found {
            f.language = language_of(&f.language);
            self.sidecars.push(f);
        }
    }

    /// The picture a film is: one marked default that isn't simply the first (tools mark the first by themselves, so
    /// that says nothing), else the largest, else the first. An index into `video`; None with no picture.
    pub fn main(&self) -> Option<usize> {
        let defaults: Vec<usize> = self.video.iter().enumerate().filter(|(_, v)| v.default).map(|(i, _)| i).collect();
        if let [i] = defaults[..]
            && i > 0
        {
            return Some(i);
        }
        let mut best: Option<usize> = None;
        for (i, v) in self.video.iter().enumerate() {
            if best.is_none_or(|b| {
                u64::from(v.width) * u64::from(v.height)
                    > u64::from(self.video[b].width) * u64::from(self.video[b].height)
            }) {
                best = Some(i);
            }
        }
        best
    }

    /// Which language the film was made in, and how that's known.
    pub fn original_language(&self) -> Option<(String, &'static str)> {
        if !self.original.is_empty() {
            return Some((self.original.clone(), "from this title's details"));
        }
        if let Some(a) = self.audio.iter().find(|a| a.original && !a.language.is_empty()) {
            return Some((a.language.clone(), "the file marks that track as the original"));
        }
        if let Some(a) =
            self.audio.iter().find(|a| a.default && !a.commentary && !a.description && !a.language.is_empty())
        {
            return Some((a.language.clone(), "the file's default track, since nothing says otherwise"));
        }
        self.audio
            .iter()
            .find(|a| !a.commentary && !a.description && !a.language.is_empty())
            .map(|a| (a.language.clone(), "the file's first track, since nothing says otherwise"))
    }

    pub(crate) fn has_audio_language(&self, lang: &str) -> bool {
        self.audio.iter().any(|a| a.language == lang)
    }
}

fn video_stream(st: &StreamInfo, language: String, title: String) -> VideoStream {
    let v = st.video.clone().unwrap_or_default();
    let range = picture_range(st);
    let profile = st.profile.clone().unwrap_or_default();
    let lower = profile.to_ascii_lowercase();
    let turned = matches!(v.rotation.rem_euclid(180), 90);
    let (width, height) = if turned { (v.height, v.width) } else { (v.width, v.height) };
    let pixel = v
        .sample_aspect
        .as_deref()
        .and_then(|r| r.split_once(':'))
        .and_then(|(w, h)| Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?)))
        .filter(|(w, h)| *w > 0.0 && *h > 0.0)
        .map_or(1.0, |(w, h)| if turned { h / w } else { w / h });
    let fps = v.frame_rate.map_or(0.0, |(n, d)| f64::from(n) / f64::from(d));
    let depth = v.bit_depth.map_or_else(
        || v.pixel_format.as_deref().map_or(8, |p| u32::from(wms_media::bit_depth_from_pixel_format(p))),
        u32::from,
    );
    VideoStream {
        index: st.index,
        codec: st.codec.clone(),
        mvc: v.stereo == Some(Stereo3d::MultiView) || lower.contains("stereo") || lower.contains("multiview"),
        profile,
        tag: st.codec_tag.clone(),
        pix_fmt: v.pixel_format.clone().unwrap_or_default(),
        width,
        height,
        pixel,
        depth,
        range,
        dynamic: dynamic_range_name(st).unwrap_or_default(),
        dv: v.dolby_vision.is_some() || v.hdr.contains(&Hdr::DolbyVision),
        dv_profile: v.dolby_vision.map_or(0, |(p, _)| u32::from(p)),
        interlaced: v.interlaced,
        stereo: packing(v.stereo),
        variable: v.variable_frame_rate,
        fps,
        kbps: kbps(st.bitrate),
        default: st.default,
        language,
        title,
        captions: v.closed_captions,
        mastering: v.mastering_display.clone().unwrap_or_default(),
        content_light: v.content_light.clone().unwrap_or_default(),
    }
}

fn audio_stream(st: &StreamInfo, language: String, title: String) -> AudioStream {
    let a = st.audio.clone().unwrap_or_default();
    let profile = st.profile.clone().unwrap_or_default();
    let description = st.accessibility || DESCRIPTION.is_match(&title);
    AudioStream {
        index: st.index,
        codec: st.codec.clone(),
        channels: a.channels,
        language,
        default: st.default,
        commentary: !description && (a.commentary || COMMENTARY.is_match(&title)),
        description,
        original: a.original,
        lossless: is_lossless(&st.codec, &profile),
        objects: a.objects,
        kbps: kbps(st.bitrate),
        profile,
        title,
    }
}

/// A language in a person's words.
pub fn language_words(code: &str) -> String {
    if code.is_empty() {
        return "No language".into();
    }
    language_name(code).map_or_else(|| code.to_ascii_uppercase(), str::to_string)
}

/// The form a language is written in inside files: three letters, which is all an MP4 can hold.
pub fn file_language(code: &str) -> String {
    const THREE: [(&str, &str); 29] = [
        ("en", "eng"),
        ("nl", "dut"),
        ("fr", "fre"),
        ("de", "ger"),
        ("es", "spa"),
        ("it", "ita"),
        ("pt", "por"),
        ("ja", "jpn"),
        ("zh", "chi"),
        ("ko", "kor"),
        ("ru", "rus"),
        ("sv", "swe"),
        ("da", "dan"),
        ("no", "nor"),
        ("fi", "fin"),
        ("pl", "pol"),
        ("cs", "cze"),
        ("hu", "hun"),
        ("el", "gre"),
        ("tr", "tur"),
        ("he", "heb"),
        ("ar", "ara"),
        ("hi", "hin"),
        ("th", "tha"),
        ("ro", "rum"),
        ("uk", "ukr"),
        ("vi", "vie"),
        ("id", "ind"),
        ("ca", "cat"),
    ];
    THREE.iter().find(|(short, _)| *short == code).map_or_else(|| code.to_string(), |(_, long)| (*long).to_string())
}

/// A codec in a person's words.
pub fn codec_name(id: &str) -> String {
    match id {
        "h264" => "H.264",
        "hevc" => "H.265",
        "av1" => "AV1",
        "vp9" => "VP9",
        "vp8" => "VP8",
        "mpeg2video" => "MPEG-2",
        "mpeg4" => "MPEG-4",
        "msmpeg4v3" => "DivX 3",
        "aac" => "AAC",
        "ac3" => "Dolby Digital",
        "eac3" => "Dolby Digital Plus",
        "truehd" => "Dolby TrueHD",
        "dts" => "DTS",
        "flac" => "FLAC",
        "opus" => "Opus",
        "vorbis" => "Vorbis",
        "mp3" => "MP3",
        "mp2" => "MP2",
        "alac" => "ALAC",
        "subrip" => "SRT text",
        "ass" | "ssa" => "styled text (ASS)",
        "webvtt" => "WebVTT text",
        "mov_text" => "MP4 text",
        "hdmv_pgs_subtitle" => "Blu-ray pictures (PGS)",
        "dvd_subtitle" => "DVD pictures (VobSub)",
        "dvb_subtitle" => "broadcast pictures (DVB)",
        "xsub" => "DivX pictures",
        c if c.starts_with("pcm_") => "PCM",
        c => return c.to_ascii_uppercase(),
    }
    .to_string()
}

/// A channel count in a person's words.
pub fn channel_words(n: u32) -> String {
    match n {
        0 => String::new(),
        1 => "mono".into(),
        2 => "stereo".into(),
        3 => "2.1".into(),
        6 => "5.1".into(),
        7 => "6.1".into(),
        8 => "7.1".into(),
        n => format!("{n} channels"),
    }
}

impl AudioStream {
    /// The track in a person's words.
    pub fn describe(&self) -> String {
        let mut kind = codec_name(&self.codec);
        if self.objects {
            kind.push_str(" with objects");
        } else if self.lossless && self.codec == "dts" {
            kind = "DTS-HD MA".into();
        }
        let mut words = vec![language_words(&self.language), kind];
        let c = channel_words(self.channels);
        if !c.is_empty() {
            words.push(c);
        }
        let mut s = words.join(", ");
        if self.commentary {
            s.push_str(" (commentary)");
        } else if self.description {
            s.push_str(" (audio description)");
        }
        if !self.title.is_empty() && !self.commentary && !self.description {
            s.push_str(&format!(" \"{}\"", self.title));
        }
        s
    }
}

impl SubStream {
    /// The track in a person's words.
    pub fn describe(&self) -> String {
        let mut s = format!("{}, {}", language_words(&self.language), codec_name(&self.codec));
        if self.forced {
            s.push_str(" (forced)");
        } else if self.sdh {
            s.push_str(" (SDH)");
        }
        s
    }
}

impl VideoStream {
    /// The picture in a person's words.
    pub fn describe(&self) -> String {
        let mut s = format!("{}, {}x{}", codec_name(&self.codec), self.width, self.height);
        if self.depth > 8 {
            s.push_str(&format!(", {}-bit", self.depth));
        }
        if !self.dynamic.is_empty() {
            s.push_str(&format!(", {}", self.dynamic));
        } else if self.range == PictureRange::Hdr10 {
            s.push_str(", HDR10");
        } else if self.range == PictureRange::Hlg {
            s.push_str(", HLG");
        }
        if self.interlaced {
            s.push_str(", interlaced");
        }
        if self.variable {
            s.push_str(", variable frame rate");
        }
        match self.stereo {
            Some(Packing::Sbs) => s.push_str(", 3D side by side"),
            Some(Packing::Tab) => s.push_str(", 3D top and bottom"),
            None => {}
        }
        s
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use super::*;

    pub fn h264(height: u32) -> VideoStream {
        VideoStream {
            index: 0,
            codec: "h264".into(),
            profile: String::new(),
            tag: String::new(),
            pix_fmt: "yuv420p".into(),
            width: height * 16 / 9,
            height,
            pixel: 1.0,
            depth: 8,
            range: PictureRange::Sdr,
            dynamic: String::new(),
            dv: false,
            dv_profile: 0,
            interlaced: false,
            stereo: None,
            mvc: false,
            variable: false,
            fps: 24.0,
            kbps: 0,
            default: true,
            language: String::new(),
            title: String::new(),
            captions: false,
            mastering: String::new(),
            content_light: String::new(),
        }
    }

    pub fn audio(index: u32, codec: &str, channels: u32, language: &str) -> AudioStream {
        AudioStream {
            index,
            codec: codec.into(),
            profile: String::new(),
            channels,
            language: language.into(),
            title: String::new(),
            default: false,
            commentary: false,
            description: false,
            original: false,
            lossless: false,
            objects: false,
            kbps: 0,
        }
    }

    pub fn sub(index: u32, codec: &str, language: &str) -> SubStream {
        SubStream {
            index,
            codec: codec.into(),
            language: language.into(),
            title: String::new(),
            default: false,
            forced: false,
            sdh: false,
            text: is_text_subtitle(codec),
        }
    }

    fn stream(index: u32, kind: StreamKind, codec: &str) -> StreamInfo {
        StreamInfo {
            index,
            kind,
            codec: codec.into(),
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

    /// Port of TestMainPicture.
    #[test]
    fn main_picture() {
        let mk = |defaults: [bool; 2], sizes: [(u32, u32); 2]| {
            let mut s = Source::default();
            for (i, (w, h)) in sizes.into_iter().enumerate() {
                let mut v = h264(h);
                v.index = i as u32;
                (v.width, v.height, v.default) = (w, h, defaults[i]);
                s.video.push(v);
            }
            s
        };
        assert_eq!(
            mk([false, false], [(320, 240), (1920, 1080)]).main(),
            Some(1),
            "the largest is the main one when nothing says"
        );
        assert_eq!(mk([true, false], [(320, 240), (1920, 1080)]).main(), Some(1), "tools mark the first by themselves");
        assert_eq!(
            mk([false, true], [(1920, 1080), (320, 240)]).main(),
            Some(1),
            "a later stream marked default is the main one"
        );
        assert_eq!(
            mk([true, true], [(1920, 1080), (320, 240)]).main(),
            Some(0),
            "marking them all says nothing, so the largest it is"
        );
        assert_eq!(Source::default().main(), None);
    }

    /// Port of TestCleanTitle.
    #[test]
    fn titles_are_cleaned() {
        assert_eq!(clean_title("a\nb\0c"), "abc");
        assert_eq!(clean_title(&"x".repeat(500)).len(), 200);
        assert_eq!(clean_title("  spaced  "), "spaced");
        // A multi-byte character at the cut isn't split.
        assert!(clean_title(&"é".repeat(150)).len() <= 200);
    }

    /// Port of the lossless and object checks of TestObjectAudioKeptInMKV.
    #[test]
    fn lossless_and_languages() {
        assert!(
            is_lossless("dts", "DTS-HD MA")
                && !is_lossless("dts", "DTS")
                && is_lossless("pcm_s24le", "")
                && is_lossless("truehd", "")
        );
        assert!(!is_lossless("aac", ""));
        assert_eq!(language_of("und"), "");
        assert_eq!(language_of("eng"), "en");
        assert_eq!(language_of("ja-JP"), "ja");
        assert_eq!(file_language("en"), "eng");
        assert_eq!(file_language("xx"), "xx");
        assert_eq!(language_words(""), "No language");
        assert_eq!(language_words("en"), "English");
    }

    #[test]
    fn inspect_reads_a_probe() {
        let mut info = MediaInfo {
            duration_ms: Some(60_000),
            size: Some(1_000_000),
            bitrate: Some(2_000_000),
            ..MediaInfo::default()
        };
        let mut v = stream(0, StreamKind::Video, "hevc");
        v.video = Some(wms_media::VideoFacts {
            width: 1080,
            height: 1920,
            rotation: 90,
            bit_depth: Some(10),
            frame_rate: Some((24000, 1001)),
            color_transfer: Some("smpte2084".into()),
            hdr: vec![Hdr::Hdr10, Hdr::Hdr10Plus],
            variable_frame_rate: true,
            mastering_display: Some("G(1,2)B(3,4)R(5,6)WP(7,8)L(9,1)".into()),
            ..wms_media::VideoFacts::default()
        });
        let mut cover = stream(1, StreamKind::Video, "mjpeg");
        cover.video = Some(wms_media::VideoFacts { still: true, ..wms_media::VideoFacts::default() });
        // A still with no flag, beside a real picture, is a cover too.
        let loose = stream(2, StreamKind::Video, "png");
        let mut a = stream(3, StreamKind::Audio, "eac3");
        a.language = Some("fre".into());
        a.title = Some("Director's commentary\n".into());
        a.audio = Some(wms_media::AudioFacts { channels: 6, objects: true, ..wms_media::AudioFacts::default() });
        let mut d = stream(4, StreamKind::Audio, "ac3");
        d.accessibility = true;
        let mut t = stream(5, StreamKind::Subtitle, "subrip");
        t.title = Some("English forced".into());
        let pgs = stream(6, StreamKind::Subtitle, "hdmv_pgs_subtitle");
        let mut f = stream(7, StreamKind::Attachment, "ttf");
        f.filename = Some("font.ttf".into());
        let data = stream(8, StreamKind::Data, "bin_data");
        info.streams = vec![v, cover, loose, a, d, t, pgs, f, data];
        let s = Source::inspect(Path::new("/m/Film.MKV"), &info);
        assert_eq!((s.ext.as_str(), s.duration, s.size, s.kbps), ("mkv", 60.0, 1_000_000, 2000));
        assert_eq!(s.video.len(), 1);
        let v = &s.video[0];
        assert_eq!((v.width, v.height, v.depth), (1920, 1080, 10), "a turned picture is measured as shown");
        assert_eq!(
            (v.range, v.dynamic.as_str(), v.variable, v.mastering.as_str()),
            (PictureRange::Hdr10, "HDR10+", true, "G(1,2)B(3,4)R(5,6)WP(7,8)L(9,1)")
        );
        assert_eq!(s.covers.iter().map(|c| (c.index, c.number)).collect::<Vec<_>>(), [(1, 1), (2, 2)]);
        assert_eq!(s.audio.len(), 2);
        assert!(
            s.audio[0].commentary
                && !s.audio[0].description
                && s.audio[0].objects
                && s.audio[0].language == "fr"
                && s.audio[0].title == "Director's commentary"
        );
        assert!(s.audio[1].description && !s.audio[1].commentary);
        assert!(s.subs[0].forced && s.subs[0].text && !s.subs[1].text);
        assert_eq!((s.attachments.len(), s.other.len()), (1, 1));
        assert_eq!(s.audio[0].describe(), "French, Dolby Digital Plus with objects, 5.1 (commentary)");
        assert_eq!(s.subs[0].describe(), "No language, SRT text (forced)");
        // Alone, a Motion JPEG is the film.
        let only = MediaInfo { streams: vec![stream(0, StreamKind::Video, "mjpeg")], ..MediaInfo::default() };
        let s = Source::inspect(Path::new("/m/a.avi"), &only);
        assert_eq!((s.video.len(), s.covers.len()), (1, 0));
    }

    #[test]
    fn titles_say_what_a_track_is() {
        assert!(
            COMMENTARY.is_match("Director's Track")
                && COMMENTARY.is_match("Commentary")
                && !COMMENTARY.is_match("Comments")
        );
        assert!(
            DESCRIPTION.is_match("English AD")
                && DESCRIPTION.is_match("Audio Description")
                && !DESCRIPTION.is_match("Dad")
        );
        assert!(SDH.is_match("English SDH") && SDH.is_match("CC") && !SDH.is_match("Accent"));
        assert!(FORCED.is_match("Forced") && FORCED.is_match("Signs & Songs") && !FORCED.is_match("Enforced"));
    }
}
