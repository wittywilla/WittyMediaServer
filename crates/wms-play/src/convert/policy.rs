// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a library's files should become: the recipe ([`Policy`], LIB2-092, LIB2-093), what a run does with the file it
//! was given ([`Output`], LIB2-094) and how conversions run on this server ([`Settings`], LIB2-111, LIB2-112,
//! LIB2-115). Every value ends up as one of a few known words, a small number or a language code, so nothing a request
//! says can become an FFmpeg option.

use serde::{Deserialize, Serialize};

use super::Error;
use crate::plan::normalize_language;

/// What a run does with the file it was given (LIB2-094).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Output {
    /// The new file takes the name; the old one moves to a hidden folder beside it.
    Keep,
    /// The new file takes the name; the old one is deleted once the library has been told.
    Replace,
    /// The old file stays in use; the new one is written next to it with the converted name part.
    Beside,
}

/// Which codecs a recipe converts the picture to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoCodec {
    /// Never convert the picture.
    Keep,
    /// H.264.
    H264,
    /// H.265.
    Hevc,
    /// AV1.
    Av1,
}

impl VideoCodec {
    /// FFmpeg's name for the codec; empty for [`VideoCodec::Keep`].
    pub fn name(self) -> &'static str {
        match self {
            VideoCodec::Keep => "",
            VideoCodec::H264 => "h264",
            VideoCodec::Hevc => "hevc",
            VideoCodec::Av1 => "av1",
        }
    }
}

/// The container of the new file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContainerChoice {
    /// Matroska.
    Mkv,
    /// MP4.
    Mp4,
    /// A file already in MKV or MP4 stays so; others go to MKV.
    Keep,
}

/// How fast an encoder is asked to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speed {
    /// Quicker, larger.
    Faster,
    /// The middle.
    Balanced,
    /// Slower, smaller.
    Slower,
}

impl Speed {
    /// The word the encoder option tables use.
    pub fn word(self) -> &'static str {
        match self {
            Speed::Faster => "faster",
            Speed::Balanced => "balanced",
            Speed::Slower => "slower",
        }
    }
}

/// What becomes of HDR pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HdrChoice {
    /// Stay HDR.
    Keep,
    /// Become an ordinary picture.
    Tonemap,
    /// Leave these files alone.
    Refuse,
}

/// What becomes of Dolby Vision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DolbyChoice {
    /// Kept only by leaving the picture untouched, else the file is left alone.
    Keep,
    /// Convert from the layer other players show, losing Dolby Vision.
    Base,
}

/// What becomes of 3D pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThreeDChoice {
    /// As stored.
    Keep,
    /// One eye (the left).
    Flatten,
    /// Leave these files alone.
    Refuse,
}

/// A yes-or-no choice about a kind of track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeepDrop {
    /// Keep it.
    Keep,
    /// Remove it.
    Drop,
}

/// Which tracks stay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackKeep {
    /// Every track.
    All,
    /// The chosen languages (and, if asked, the original).
    Languages,
    /// No track (subtitles only).
    None,
}

/// What sound is converted to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioCodecChoice {
    /// Copy every track.
    Keep,
    /// AAC.
    Aac,
    /// Dolby Digital.
    Ac3,
    /// Dolby Digital Plus.
    Eac3,
    /// Opus.
    Opus,
}

/// Lossless and object sound: keep or convert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeepConvert {
    /// Keep it as it is.
    Keep,
    /// Convert it.
    Convert,
}

/// What becomes of forced subtitles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ForcedChoice {
    /// Keep the track.
    Keep,
    /// Remove it.
    Drop,
    /// Draw into the picture (which means converting the picture).
    Burn,
    /// Draw in only those stored as pictures, which can't stay in every container.
    BurnImages,
}

/// What becomes of subtitles stored as pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageChoice {
    /// Keep them (which keeps the file an MKV).
    Keep,
    /// Remove them.
    Drop,
    /// Blu-ray ones to a `.sup` file beside the video when the output can't hold them.
    Export,
}

/// What becomes of text subtitles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextChoice {
    /// As they are.
    Keep,
    /// Plain SubRip text, losing styling.
    Srt,
}

/// What becomes of subtitle files beside the video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidecarChoice {
    /// Leave them.
    Leave,
    /// Put them inside the new file.
    Embed,
}

/// Which preset a policy started from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PresetId {
    /// MP4, H.264 and AAC for any device.
    Compatible,
    /// A much more efficient picture.
    SaveSpace,
    /// Nothing re-encoded.
    BestQuality,
    /// A person changed something.
    Custom,
}

/// What becomes of the picture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoPolicy {
    /// `keep` never converts the picture.
    pub codec: VideoCodec,
    /// Other codecs left as they are rather than converted.
    #[serde(default)]
    pub accept: Vec<String>,
    /// Constant quality on the familiar scale: 18 looks like the source, 23 is good, 28 is small.
    pub quality: u32,
    /// Encoder speed.
    pub speed: Speed,
    /// Taller pictures are scaled down. 0 keeps the size.
    #[serde(default)]
    pub max_height: u32,
    /// HDR pictures.
    pub hdr: HdrChoice,
    /// Dolby Vision pictures.
    pub dolby_vision: DolbyChoice,
    /// 10-bit and deeper pictures become 8-bit.
    #[serde(default)]
    pub eight_bit: bool,
    /// An interlaced picture is deinterlaced, which also means converted.
    #[serde(default)]
    pub deinterlace: bool,
    /// A variable frame rate becomes a constant one.
    #[serde(default)]
    pub constant_rate: bool,
    /// 3D pictures.
    pub three_d: ThreeDChoice,
    /// Other picture streams beside the main one.
    pub extra_video: KeepDrop,
    /// The new file must be this much smaller or the old one stays (0 to 90).
    #[serde(default)]
    pub min_saving_percent: u32,
    /// 1080p pictures below this rate are left alone (scaled for other sizes); 0 to 200000.
    #[serde(default)]
    pub skip_below_kbps: u32,
}

/// Which sound tracks stay, in what order, and in what form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioPolicy {
    /// All, or the languages in `languages` (and, if asked, the original).
    pub keep: TrackKeep,
    /// Languages, in the order wanted.
    #[serde(default)]
    pub languages: Vec<String>,
    /// Keep the language the film was made in.
    #[serde(default)]
    pub keep_original: bool,
    /// Tracks with no language.
    pub untagged: KeepDrop,
    /// Label those tracks with this language.
    #[serde(default)]
    pub untagged_as: String,
    /// Commentary tracks.
    pub commentary: KeepDrop,
    /// Audio description tracks.
    pub description: KeepDrop,
    /// The language that plays first; empty keeps what the file says.
    #[serde(default)]
    pub default: String,
    /// What to convert to; `keep` copies every track. A track is always converted if the container can't hold it.
    pub codec: AudioCodecChoice,
    /// Codecs left as they are.
    #[serde(default)]
    pub accept: Vec<String>,
    /// Lossless sound (TrueHD, DTS-HD MA, FLAC, PCM).
    pub lossless: KeepConvert,
    /// Object sound (Atmos, DTS:X). Converting loses the objects.
    pub objects: KeepConvert,
    /// 0 keeps the channels; otherwise wider tracks are converted down (2, 6 or 8).
    #[serde(default)]
    pub max_channels: u32,
    /// Adds a stereo track beside a surround one that has none.
    #[serde(default)]
    pub add_stereo: bool,
    /// Puts the stereo track ahead of the surround track, so plain devices start with it.
    #[serde(default)]
    pub stereo_first: bool,
}

/// Which subtitles stay and how.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitlePolicy {
    /// All, the languages in `languages`, or none.
    pub keep: TrackKeep,
    /// Languages kept.
    #[serde(default)]
    pub languages: Vec<String>,
    /// Forced (only foreign dialogue) tracks.
    pub forced: ForcedChoice,
    /// Subtitles with sound descriptions for people who can't hear.
    pub sdh: KeepDrop,
    /// Tracks with no language.
    pub untagged: KeepDrop,
    /// Subtitles stored as pictures (Blu-ray PGS, DVD): they can't become text without character recognition.
    pub images: ImageChoice,
    /// Text subtitles. A container that can't hold a format gets its own, whatever this says.
    pub text: TextChoice,
    /// Subtitle files beside the video.
    pub sidecars: SidecarChoice,
}

/// A complete recipe for converting a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    /// Which preset this started from; `custom` once a person changed something.
    pub preset: PresetId,
    /// The container of the new file.
    pub container: ContainerChoice,
    /// The picture.
    pub video: VideoPolicy,
    /// The sound.
    pub audio: AudioPolicy,
    /// The subtitles.
    pub subtitles: SubtitlePolicy,
}

/// A preset as a person reads it when choosing.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetInfo {
    /// Its id.
    pub id: PresetId,
    /// Its name.
    pub name: &'static str,
    /// One sentence.
    pub summary: &'static str,
    /// The place to see exactly what it does.
    pub details: Vec<&'static str>,
    /// What it costs the machine.
    pub cost: &'static str,
    /// The recipe.
    pub policy: Policy,
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

/// The three plain choices (LIB2-092). Their details are the place to see exactly what each does, and a person can
/// change any of it, which makes it custom.
pub fn presets() -> Vec<PresetInfo> {
    vec![
        PresetInfo {
            id: PresetId::Compatible,
            name: "Make everything play on any device",
            summary: "Files become MP4 with H.264 picture and AAC sound, which every phone, TV, tablet and browser plays without the server converting anything.",
            details: vec![
                "Pictures taller than 1080p are made 1080p. HDR becomes an ordinary picture.",
                "A stereo AAC track comes first, and a surround track stays beside it where one exists.",
                "Text subtitles are kept. Subtitles stored as pictures can't go in an MP4: forced ones are burned in, and Blu-ray ones are saved as a file beside the video.",
                "Files that already fit are left alone.",
            ],
            cost: "Heavy work for the processor. Files may grow if they were very efficient to begin with.",
            policy: Policy {
                preset: PresetId::Compatible,
                container: ContainerChoice::Mp4,
                video: VideoPolicy {
                    codec: VideoCodec::H264,
                    accept: vec![],
                    quality: 21,
                    speed: Speed::Balanced,
                    max_height: 1080,
                    hdr: HdrChoice::Tonemap,
                    dolby_vision: DolbyChoice::Base,
                    eight_bit: true,
                    deinterlace: true,
                    constant_rate: true,
                    three_d: ThreeDChoice::Keep,
                    extra_video: KeepDrop::Drop,
                    min_saving_percent: 0,
                    skip_below_kbps: 0,
                },
                audio: AudioPolicy {
                    keep: TrackKeep::All,
                    languages: vec![],
                    keep_original: true,
                    untagged: KeepDrop::Keep,
                    untagged_as: String::new(),
                    commentary: KeepDrop::Keep,
                    description: KeepDrop::Keep,
                    default: String::new(),
                    codec: AudioCodecChoice::Aac,
                    accept: strings(&["aac", "ac3", "eac3"]),
                    lossless: KeepConvert::Convert,
                    objects: KeepConvert::Keep,
                    max_channels: 6,
                    add_stereo: true,
                    stereo_first: true,
                },
                subtitles: SubtitlePolicy {
                    keep: TrackKeep::All,
                    languages: vec![],
                    forced: ForcedChoice::BurnImages,
                    sdh: KeepDrop::Keep,
                    untagged: KeepDrop::Keep,
                    images: ImageChoice::Export,
                    text: TextChoice::Keep,
                    sidecars: SidecarChoice::Leave,
                },
            },
        },
        PresetInfo {
            id: PresetId::SaveSpace,
            name: "Save space",
            summary: "Pictures are converted to a much more efficient format, usually taking 30 to 60% less room for a picture that looks the same to most people.",
            details: vec![
                "Uses H.265 (HEVC) when this server's FFmpeg can, otherwise a higher-compression H.264.",
                "HDR stays HDR. Dolby Vision files are left as they are.",
                "Lossless sound such as TrueHD or DTS-HD MA becomes Dolby Digital Plus. Other sound is left alone.",
                "Every track and subtitle stays, and files already in an efficient format are left alone.",
                "If a new file doesn't come out at least 10% smaller, the old one stays.",
            ],
            cost: "The slowest choice for the processor. Older devices may need the server to convert these files while playing.",
            policy: Policy {
                preset: PresetId::SaveSpace,
                container: ContainerChoice::Keep,
                video: VideoPolicy {
                    codec: VideoCodec::Hevc,
                    accept: strings(&["hevc", "av1", "vp9"]),
                    quality: 23,
                    speed: Speed::Balanced,
                    max_height: 0,
                    hdr: HdrChoice::Keep,
                    dolby_vision: DolbyChoice::Keep,
                    eight_bit: false,
                    deinterlace: true,
                    constant_rate: false,
                    three_d: ThreeDChoice::Keep,
                    extra_video: KeepDrop::Keep,
                    min_saving_percent: 10,
                    skip_below_kbps: 2000,
                },
                audio: AudioPolicy {
                    keep: TrackKeep::All,
                    languages: vec![],
                    keep_original: true,
                    untagged: KeepDrop::Keep,
                    untagged_as: String::new(),
                    commentary: KeepDrop::Keep,
                    description: KeepDrop::Keep,
                    default: String::new(),
                    codec: AudioCodecChoice::Eac3,
                    accept: vec![],
                    lossless: KeepConvert::Convert,
                    objects: KeepConvert::Keep,
                    max_channels: 0,
                    add_stereo: false,
                    stereo_first: false,
                },
                subtitles: SubtitlePolicy {
                    keep: TrackKeep::All,
                    languages: vec![],
                    forced: ForcedChoice::Keep,
                    sdh: KeepDrop::Keep,
                    untagged: KeepDrop::Keep,
                    images: ImageChoice::Keep,
                    text: TextChoice::Keep,
                    sidecars: SidecarChoice::Leave,
                },
            },
        },
        PresetInfo {
            id: PresetId::BestQuality,
            name: "Keep the best quality",
            summary: "Picture and sound aren't touched at all. Files are tidied into MKV, with the tracks you want in the order you want, and a stereo track added where only surround exists.",
            details: vec![
                "Nothing is re-encoded, so nothing can look or sound worse, and it's quick even on small machines.",
                "Everything is kept unless you choose languages below.",
                "A file in a format no device can play still won't play: the server converts that one while it plays.",
            ],
            cost: "Very little: mostly copying, plus a short conversion for an added stereo track.",
            policy: Policy {
                preset: PresetId::BestQuality,
                container: ContainerChoice::Mkv,
                video: VideoPolicy {
                    codec: VideoCodec::Keep,
                    accept: vec![],
                    quality: 0,
                    speed: Speed::Balanced,
                    max_height: 0,
                    hdr: HdrChoice::Keep,
                    dolby_vision: DolbyChoice::Keep,
                    eight_bit: false,
                    deinterlace: false,
                    constant_rate: false,
                    three_d: ThreeDChoice::Keep,
                    extra_video: KeepDrop::Keep,
                    min_saving_percent: 0,
                    skip_below_kbps: 0,
                },
                audio: AudioPolicy {
                    keep: TrackKeep::All,
                    languages: vec![],
                    keep_original: true,
                    untagged: KeepDrop::Keep,
                    untagged_as: String::new(),
                    commentary: KeepDrop::Keep,
                    description: KeepDrop::Keep,
                    default: String::new(),
                    codec: AudioCodecChoice::Keep,
                    accept: vec![],
                    lossless: KeepConvert::Keep,
                    objects: KeepConvert::Keep,
                    max_channels: 0,
                    add_stereo: true,
                    stereo_first: false,
                },
                subtitles: SubtitlePolicy {
                    keep: TrackKeep::All,
                    languages: vec![],
                    forced: ForcedChoice::Keep,
                    sdh: KeepDrop::Keep,
                    untagged: KeepDrop::Keep,
                    images: ImageChoice::Keep,
                    text: TextChoice::Keep,
                    sidecars: SidecarChoice::Leave,
                },
            },
        },
    ]
}

/// A preset's recipe. None for `custom`.
pub fn preset_policy(id: PresetId) -> Option<Policy> {
    presets().into_iter().find(|p| p.id == id).map(|p| p.policy)
}

/// Tidies a list a person gave: short base codes, at most 32, no repeats.
fn language_list(what: &str, input: &[String]) -> Result<Vec<String>, Error> {
    if input.len() > 32 {
        return Err(Error::invalid(format!("{what}: at most 32 languages")));
    }
    let mut out: Vec<String> = Vec::with_capacity(input.len());
    for l in input {
        let n = normalize_language(l);
        if n.is_empty() || n.len() > 8 || !n.bytes().all(|b| b.is_ascii_lowercase()) {
            return Err(Error::invalid(format!("{what}: {l:?} isn't a language code")));
        }
        if !out.contains(&n) {
            out.push(n);
        }
    }
    Ok(out)
}

fn codec_list(what: &str, input: &[String]) -> Result<(), Error> {
    if input.len() > 32 {
        return Err(Error::invalid(format!("{what}: too long a list")));
    }
    for c in input {
        let ok = !c.is_empty()
            && c.len() <= 32
            && c.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
        if !ok {
            return Err(Error::invalid(format!("{what}: {c:?} isn't a codec")));
        }
    }
    Ok(())
}

impl Policy {
    /// Checks a recipe from outside and tidies its lists (LIB2-093): quality 14 to 36 (unless the picture isn't
    /// converted), height 0 to 4320, saving 0 to 90 percent, skip-below up to 200000 kbps, audio channels 2, 6, 8 or no
    /// limit, codec lists and language lists. It stands between a request and FFmpeg's command line. The words
    /// themselves (container, codec, choices) are enums, so an unknown one never gets this far.
    pub fn validate(&mut self) -> Result<(), Error> {
        codec_list("video codecs left alone", &self.video.accept)?;
        codec_list("audio codecs left alone", &self.audio.accept)?;
        if self.audio.keep == TrackKeep::None {
            return Err(Error::invalid("audio tracks can't be none: choose one of all, languages"));
        }
        if self.video.codec != VideoCodec::Keep && !(14..=36).contains(&self.video.quality) {
            return Err(Error::invalid("video quality must be between 14 and 36"));
        }
        if self.video.max_height > 4320 {
            return Err(Error::invalid("the maximum picture height must be between 0 and 4320"));
        }
        if self.video.min_saving_percent > 90 {
            return Err(Error::invalid("the smallest saving must be between 0 and 90%"));
        }
        if self.video.skip_below_kbps > 200_000 {
            return Err(Error::invalid("that bitrate is out of range"));
        }
        if !matches!(self.audio.max_channels, 0 | 2 | 6 | 8) {
            return Err(Error::invalid("audio channels can be 2, 6, 8, or no limit"));
        }
        self.audio.languages = language_list("audio languages", &self.audio.languages)?;
        self.subtitles.languages = language_list("subtitle languages", &self.subtitles.languages)?;
        if self.audio.keep == TrackKeep::Languages && self.audio.languages.is_empty() && !self.audio.keep_original {
            return Err(Error::invalid("choose at least one audio language, or keep the original language"));
        }
        if self.subtitles.keep == TrackKeep::Languages && self.subtitles.languages.is_empty() {
            return Err(Error::invalid("choose at least one subtitle language, or keep none"));
        }
        if !self.audio.default.is_empty() {
            self.audio.default =
                language_list("default audio language", std::slice::from_ref(&self.audio.default))?.remove(0);
        }
        if !self.audio.untagged_as.is_empty() {
            self.audio.untagged_as =
                language_list("language for untagged audio", std::slice::from_ref(&self.audio.untagged_as))?.remove(0);
        }
        Ok(())
    }

    /// A stable name for a recipe, for remembering what it did to a file (LIB2-109): a hash of its JSON.
    pub fn hash(&self) -> String {
        use sha2::{Digest, Sha256};
        let json = serde_json::to_vec(self).unwrap_or_default();
        let sum = Sha256::digest(&json);
        sum.iter().take(8).map(|b| format!("{b:02x}")).collect()
    }
}

/// How conversions run on this server (LIB2-111, LIB2-112, LIB2-115, LIB2-108). Off until the owner has read what it
/// does to streaming and turned it on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Converting is on.
    pub enabled: bool,
    /// The warning has been read.
    pub acknowledged: bool,
    /// Files converted at the same time (1 to 8).
    pub max_jobs: u32,
    /// Threads for each conversion. 0 means half of this machine's cores.
    pub threads: u32,
    /// Other work gets the processor first.
    pub low_priority: bool,
    /// Hold conversions while anyone is playing something.
    pub pause_while_streaming: bool,
    /// Limit work to between `hours_from` and `hours_to`, on this server's clock.
    pub hours_on: bool,
    /// The hour the window opens (0 to 23).
    pub hours_from: u32,
    /// The hour the window closes (0 to 23).
    pub hours_to: u32,
    /// Allow the hardware encoders ticked on the Transcoding page.
    pub use_hardware: bool,
    /// Stop before a drive has less room than this many GB.
    pub min_free_gb: u64,
    /// Automatic runs leave a new file alone until it hasn't changed for this long.
    pub settle_seconds: u32,
}

impl Default for Settings {
    /// Suits a modest machine that's mainly there for watching things; off.
    fn default() -> Self {
        Settings {
            enabled: false,
            acknowledged: false,
            max_jobs: 1,
            threads: 0,
            low_priority: true,
            pause_while_streaming: true,
            hours_on: false,
            hours_from: 1,
            hours_to: 7,
            use_hardware: true,
            min_free_gb: 10,
            settle_seconds: 120,
        }
    }
}

impl Settings {
    /// Checks settings from outside.
    pub fn validate(&self) -> Result<(), Error> {
        let bad = |s: &str| Err(Error::invalid(s));
        if !(1..=8).contains(&self.max_jobs) {
            return bad("files at once must be between 1 and 8");
        }
        if self.threads > 256 {
            return bad("processor threads must be between 0 and 256");
        }
        if self.hours_from > 23 || self.hours_to > 23 {
            return bad("hours must be between 0 and 23");
        }
        if self.hours_on && self.hours_from == self.hours_to {
            return bad("the hours it may run can't start and end at the same time");
        }
        if !(1..=100_000).contains(&self.min_free_gb) {
            return bad("the free space to keep must be at least 1 GB");
        }
        if !(10..=86_400).contains(&self.settle_seconds) {
            return bad("the wait for new files must be between 10 seconds and a day");
        }
        if self.enabled && !self.acknowledged {
            return bad("read and accept the warning about streaming before turning this on");
        }
        Ok(())
    }

    /// Whether an hour of the day (0 to 23) is inside the window, which can cross midnight (LIB2-112). With the window off
    /// every hour is.
    pub fn in_hours(&self, hour: u32) -> bool {
        if !self.hours_on {
            return true;
        }
        if self.hours_from < self.hours_to {
            hour >= self.hours_from && hour < self.hours_to
        } else {
            hour >= self.hours_from || hour < self.hours_to
        }
    }

    /// Threads for one conversion: the setting, or half of `cores` (at least 1).
    pub fn thread_count(&self, cores: usize) -> u32 {
        if self.threads > 0 { self.threads } else { u32::try_from((cores / 2).max(1)).unwrap_or(1) }
    }

    /// The room to keep free, in bytes.
    pub fn floor_bytes(&self) -> u64 {
        self.min_free_gb << 30
    }
}

/// A library's rule: what its files should become (LIB2-108, LIB2-109).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    /// The library.
    pub library_id: i64,
    /// What the files should become.
    pub policy: Policy,
    /// What a run does with each file.
    pub output: Output,
    /// Conversions may write here even though the server has been told to keep metadata out of media folders.
    #[serde(default)]
    pub allow_writes: bool,
    /// New files are converted by themselves after a scan finds them, from `auto_since` on.
    #[serde(default)]
    pub auto: bool,
    /// When automatic conversion was turned on (Unix seconds): what's in the library from before is left to a person.
    #[serde(default)]
    pub auto_since: i64,
    /// A person saved this rule; otherwise it is the safe starting point and automatic conversion never acts on it.
    #[serde(default)]
    pub saved: bool,
}

impl Rule {
    /// The safe starting point for a library with no rule: the compatible preset, keeping the original, not saved.
    pub fn starting_point(library_id: i64) -> Rule {
        Rule {
            library_id,
            policy: preset_policy(PresetId::Compatible).unwrap_or_else(|| unreachable!("the compatible preset exists")),
            output: Output::Keep,
            allow_writes: false,
            auto: false,
            auto_since: 0,
            saved: false,
        }
    }

    /// The rule as it is stored when a person saves `self` over `previous` at `now`. Turning automatic runs on starts
    /// counting new files from now, and saving again with it still on keeps the date, or files would fall out of it.
    pub fn saved_over(mut self, previous: Option<&Rule>, now: i64) -> Rule {
        self.saved = true;
        self.auto_since = match (self.auto, previous) {
            (false, _) => 0,
            (true, Some(p)) if p.auto => p.auto_since,
            (true, _) => now,
        };
        self
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn good() -> Policy {
        preset_policy(PresetId::Compatible).unwrap()
    }

    /// Port of TestPresetsAreValid.
    #[test]
    fn presets_are_valid() {
        for p in presets() {
            let mut pol = p.policy.clone();
            pol.validate().unwrap_or_else(|e| panic!("{:?}: {e}", p.id));
            assert!(
                !p.name.is_empty() && !p.summary.is_empty() && !p.cost.is_empty() && !p.details.is_empty(),
                "{:?} says too little",
                p.id
            );
        }
        assert!(preset_policy(PresetId::Custom).is_none());
    }

    /// LIB2-092: the three recipes are what the row says.
    #[test]
    fn presets_say_what_the_row_says() {
        let c = good();
        assert_eq!(
            (c.container, c.video.codec, c.audio.codec, c.video.max_height),
            (ContainerChoice::Mp4, VideoCodec::H264, AudioCodecChoice::Aac, 1080)
        );
        assert_eq!(
            (c.video.hdr, c.video.eight_bit, c.video.deinterlace, c.video.constant_rate),
            (HdrChoice::Tonemap, true, true, true)
        );
        assert!(c.audio.stereo_first && c.audio.add_stereo);
        assert_eq!((c.subtitles.forced, c.subtitles.images), (ForcedChoice::BurnImages, ImageChoice::Export));
        let s = preset_policy(PresetId::SaveSpace).unwrap();
        assert_eq!((s.container, s.video.codec, s.video.quality), (ContainerChoice::Keep, VideoCodec::Hevc, 23));
        assert_eq!(
            (s.video.hdr, s.video.dolby_vision, s.video.min_saving_percent, s.video.skip_below_kbps),
            (HdrChoice::Keep, DolbyChoice::Keep, 10, 2000)
        );
        assert!(s.video.accept.contains(&"hevc".to_string()));
        assert_eq!((s.audio.codec, s.audio.lossless), (AudioCodecChoice::Eac3, KeepConvert::Convert));
        let b = preset_policy(PresetId::BestQuality).unwrap();
        assert_eq!(
            (b.container, b.video.codec, b.audio.codec, b.audio.add_stereo),
            (ContainerChoice::Mkv, VideoCodec::Keep, AudioCodecChoice::Keep, true)
        );
    }

    /// Port of TestValidateRefusesBadValues: the words are enums, so an unknown one fails to parse.
    #[test]
    fn validate_refuses_bad_values() {
        let json = serde_json::to_value(good()).unwrap();
        for (path, bad) in [("container", "avi -i /etc/passwd"), ("preset", "x")] {
            let mut j = json.clone();
            j[path] = bad.into();
            assert!(serde_json::from_value::<Policy>(j).is_err(), "{path}");
        }
        for (group, key, bad) in [
            ("video", "codec", "-vf"),
            ("audio", "codec", "copy;rm"),
            ("video", "hdr", "x"),
            ("subtitles", "forced", "burn all"),
        ] {
            let mut j = json.clone();
            j[group][key] = bad.into();
            assert!(serde_json::from_value::<Policy>(j).is_err(), "{group}.{key}");
        }
        type Change = fn(&mut Policy);
        let cases: [(&str, Change); 10] = [
            ("quality", |p| p.video.quality = 99),
            ("quality low", |p| p.video.quality = 13),
            ("height", |p| p.video.max_height = 4321),
            ("audio language", |p| p.audio.languages = vec!["en', evil".into()]),
            ("sub language", |p| p.subtitles.languages = vec!["a".repeat(40)]),
            ("codec list", |p| p.audio.accept = vec!["aa c".into()]),
            ("channels", |p| p.audio.max_channels = 3),
            ("nothing to keep", |p| {
                p.audio.keep = TrackKeep::Languages;
                p.audio.keep_original = false;
                p.audio.languages.clear();
            }),
            ("no sub languages", |p| {
                p.subtitles.keep = TrackKeep::Languages;
                p.subtitles.languages.clear();
            }),
            ("saving", |p| p.video.min_saving_percent = 91),
        ];
        for (name, change) in cases {
            let mut p = good();
            change(&mut p);
            assert!(p.validate().is_err(), "{name}: allowed");
        }
        let mut p = good();
        p.video.skip_below_kbps = 200_001;
        assert!(p.validate().is_err());
        p.video.skip_below_kbps = 200_000;
        p.validate().unwrap();
        // Audio can't keep none.
        let mut p = good();
        p.audio.keep = TrackKeep::None;
        assert!(p.validate().is_err());
        // The quality limit only matters when the picture is converted.
        let mut p = preset_policy(PresetId::BestQuality).unwrap();
        p.video.quality = 0;
        p.validate().unwrap();
        let mut p = good();
        p.audio.keep = TrackKeep::Languages;
        p.audio.languages = ["eng", "en", "ja-JP", "FRE"].map(String::from).to_vec();
        p.validate().unwrap();
        assert_eq!(p.audio.languages, ["en", "ja", "fr"]);
        // A default language and a label for untagged tracks are tidied too.
        p.audio.default = "ENG".into();
        p.audio.untagged_as = "jpn".into();
        p.validate().unwrap();
        assert_eq!((p.audio.default.as_str(), p.audio.untagged_as.as_str()), ("en", "ja"));
        p.audio.default = "e n".into();
        assert!(p.validate().is_err());
    }

    /// The numbers the row names, at their edges.
    #[test]
    fn custom_limits() {
        let mut p = good();
        for q in [14, 36] {
            p.video.quality = q;
            p.validate().unwrap();
        }
        p.video.max_height = 4320;
        p.video.min_saving_percent = 90;
        for ch in [0, 2, 6, 8] {
            p.audio.max_channels = ch;
            p.validate().unwrap();
        }
    }

    /// Port of TestSettingsValidate.
    #[test]
    fn settings_validate() {
        let base = || Settings { min_free_gb: 1, ..Settings::default() };
        let bad = [
            Settings { max_jobs: 0, ..base() },
            Settings { max_jobs: 99, ..base() },
            Settings { min_free_gb: 0, ..base() },
            Settings { hours_on: true, hours_from: 3, hours_to: 3, ..base() },
            Settings { hours_from: 30, ..base() },
            Settings { enabled: true, ..base() },
            Settings { threads: 257, ..base() },
            Settings { settle_seconds: 9, ..base() },
        ];
        for s in bad {
            assert!(s.validate().is_err(), "allowed {s:?}");
        }
        let good = Settings::default();
        good.validate().unwrap();
        assert!(!good.enabled, "this must start off");
        Settings { enabled: true, acknowledged: true, ..Settings::default() }.validate().unwrap();
        // The row's defaults.
        assert_eq!(
            (good.max_jobs, good.threads, good.use_hardware, good.pause_while_streaming, good.low_priority),
            (1, 0, true, true, true)
        );
        assert_eq!(
            (good.hours_on, good.hours_from, good.hours_to, good.min_free_gb, good.settle_seconds),
            (false, 1, 7, 10, 120)
        );
        assert_eq!(good.thread_count(8), 4);
        assert_eq!(good.thread_count(1), 1);
        assert_eq!(Settings { threads: 3, ..Settings::default() }.thread_count(8), 3);
        assert_eq!(good.floor_bytes(), 10 << 30);
    }

    /// Port of TestHours.
    #[test]
    fn hours_window() {
        let s = Settings { hours_on: true, hours_from: 22, hours_to: 6, ..Settings::default() };
        for (h, want) in [(21, false), (22, true), (23, true), (0, true), (5, true), (6, false), (12, false)] {
            assert_eq!(s.in_hours(h), want, "{h}");
        }
        let s = Settings { hours_on: true, hours_from: 9, hours_to: 17, ..Settings::default() };
        for (h, want) in [(8, false), (9, true), (16, true), (17, false)] {
            assert_eq!(s.in_hours(h), want, "{h}");
        }
        assert!(Settings::default().in_hours(3), "no limit means any hour");
        assert!(Settings { hours_on: false, hours_from: 9, hours_to: 17, ..Settings::default() }.in_hours(3));
    }

    /// Port of TestSettingAutoOnStartsCountingFromThen.
    #[test]
    fn turning_auto_on_starts_counting_from_then() {
        let start = Rule::starting_point(1);
        assert!(!start.auto && start.auto_since == 0 && !start.saved && start.output == Output::Keep);
        let off = start.clone().saved_over(None, 100);
        assert!(off.saved && !off.auto && off.auto_since == 0);
        let on = Rule { auto: true, ..start.clone() }.saved_over(Some(&off), 200);
        assert_eq!(on.auto_since, 200);
        // Saving again with it still on keeps the date.
        let again = Rule { auto: true, output: Output::Replace, ..start.clone() }.saved_over(Some(&on), 300);
        assert_eq!(again.auto_since, 200);
        // Off and on again starts a new count.
        let off2 = Rule { auto: false, ..start.clone() }.saved_over(Some(&again), 400);
        assert_eq!(off2.auto_since, 0);
        assert_eq!(Rule { auto: true, ..start }.saved_over(Some(&off2), 500).auto_since, 500);
    }

    #[test]
    fn the_hash_follows_the_recipe() {
        let a = good();
        let mut b = good();
        assert_eq!(a.hash(), b.hash());
        assert_eq!(a.hash().len(), 16);
        b.video.quality = 22;
        assert_ne!(a.hash(), b.hash());
    }
}
