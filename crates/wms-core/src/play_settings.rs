// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the owner decided about playing: direct play, the limits, and how video is converted.

use serde::{Deserialize, Serialize};

use crate::Error;

/// The most lines a limit can name.
const MAX_HEIGHT: u32 = 4320;
/// The rates a limit can name, in kbit/s. Below the lowest, a picture isn't worth sending.
const LIMIT_KBPS: std::ops::RangeInclusive<u32> = 250..=400_000;
/// The sound rates that can be chosen, in kbit/s.
const AUDIO_KBPS: std::ops::RangeInclusive<u32> = 32..=640;
/// The constant quality values that can be chosen. Lower is better.
const CRF: std::ops::RangeInclusive<u32> = 1..=51;
/// The top speeds that can be chosen, in hundredths.
const SPEED: std::ops::RangeInclusive<u32> = 100..=1600;

/// Which of the conversion settings count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QualityMode {
    /// The profile alone.
    #[default]
    Easy,
    /// The preset, the constant quality and the rates.
    Advanced,
    /// Those, and the owner's own FFmpeg options.
    Expert,
}

/// Speed against quality, for [`QualityMode::Easy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QualityProfile {
    /// Less work for the processor.
    Speed,
    /// Between the two.
    #[default]
    Balanced,
    /// A better picture.
    Quality,
}

/// How much time the H.264 encoder takes over a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum EncoderPreset {
    Ultrafast,
    Superfast,
    #[default]
    Veryfast,
    Faster,
    Fast,
    Medium,
    Slow,
    Slower,
    Veryslow,
}

impl EncoderPreset {
    /// The encoder's own word for it.
    pub fn as_str(self) -> &'static str {
        match self {
            EncoderPreset::Ultrafast => "ultrafast",
            EncoderPreset::Superfast => "superfast",
            EncoderPreset::Veryfast => "veryfast",
            EncoderPreset::Faster => "faster",
            EncoderPreset::Fast => "fast",
            EncoderPreset::Medium => "medium",
            EncoderPreset::Slow => "slow",
            EncoderPreset::Slower => "slower",
            EncoderPreset::Veryslow => "veryslow",
        }
    }
}

/// What converted sound becomes, on a device that plays both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SoundCodec {
    /// AAC.
    #[default]
    Aac,
    /// MP3, always in stereo.
    Mp3,
}

/// The playback settings. Kept as one value, as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlaybackSettings {
    /// Whether a file may be sent as it is.
    pub direct_play: bool,
    /// The most lines anyone is sent. 0 is no limit.
    pub max_height: u32,
    /// The most kbit/s anyone is sent, picture and sound together. 0 is no limit.
    pub max_kbps: u32,
    /// The most lines a viewer away from home is sent. 0 is no limit. Kept with the remote access choices.
    pub remote_max_height: u32,
    /// The most kbit/s a viewer away from home is sent, picture and sound together. 0 is no limit. Kept there too.
    pub remote_max_kbps: u32,
    /// Which of the settings below count.
    pub quality_mode: QualityMode,
    /// For [`QualityMode::Easy`].
    pub quality_profile: QualityProfile,
    /// The encoder's preset, for the other modes.
    pub preset: EncoderPreset,
    /// Constant quality, 1 to 51, for the other modes. Lower is better.
    pub crf: u32,
    /// The most kbit/s a converted picture may use, for the other modes. 0 is no limit.
    pub video_max_kbps: u32,
    /// The rate of converted stereo sound in kbit/s, for the other modes. 0 is the usual one.
    pub audio_kbps: u32,
    /// What converted sound becomes.
    pub sound_codec: SoundCodec,
    /// The owner's own encoder options, for [`QualityMode::Expert`]. They replace the server's.
    pub video_args: String,
    /// The owner's own output options, for [`QualityMode::Expert`]. They are added to the server's.
    pub output_args: String,
    /// The ways of using the graphics chip that are turned off, such as `pipeline:cuda`.
    pub gpu_paths_off: Vec<String>,
    /// For a weak computer: the least work for the processor wherever there's a choice.
    pub low_power: bool,
    /// The fastest anyone may play, in hundredths of the usual speed.
    pub max_speed_percent: u32,
    /// The language of the sound for whoever didn't choose one. Empty is the file's own choice.
    pub audio_language: String,
    /// The language of the subtitles for whoever didn't choose one, shown when the sound is in another. Empty shows none.
    pub subtitle_language: String,
}

impl Default for PlaybackSettings {
    fn default() -> Self {
        PlaybackSettings {
            direct_play: true,
            max_height: 0,
            max_kbps: 0,
            remote_max_height: 0,
            remote_max_kbps: 0,
            quality_mode: QualityMode::default(),
            quality_profile: QualityProfile::default(),
            preset: EncoderPreset::default(),
            crf: 21,
            video_max_kbps: 0,
            audio_kbps: 0,
            sound_codec: SoundCodec::default(),
            video_args: String::new(),
            output_args: String::new(),
            gpu_paths_off: Vec::new(),
            low_power: false,
            max_speed_percent: 400,
            audio_language: String::new(),
            subtitle_language: String::new(),
        }
    }
}

/// Playback settings to change. What's `None` stays. The FFmpeg options and the names of the chip's paths are checked by
/// the caller, which knows FFmpeg; they are checked again before they are used.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
#[allow(missing_docs)]
pub struct PlaybackSettingsChange {
    pub direct_play: Option<bool>,
    pub max_height: Option<u32>,
    pub max_kbps: Option<u32>,
    pub remote_max_height: Option<u32>,
    pub remote_max_kbps: Option<u32>,
    pub quality_mode: Option<QualityMode>,
    pub quality_profile: Option<QualityProfile>,
    pub preset: Option<EncoderPreset>,
    pub crf: Option<u32>,
    pub video_max_kbps: Option<u32>,
    pub audio_kbps: Option<u32>,
    pub sound_codec: Option<SoundCodec>,
    pub video_args: Option<String>,
    pub output_args: Option<String>,
    pub gpu_paths_off: Option<Vec<String>>,
    pub low_power: Option<bool>,
    pub max_speed_percent: Option<u32>,
    pub audio_language: Option<String>,
    pub subtitle_language: Option<String>,
}

impl PlaybackSettings {
    /// What is kept as the playback setting: everything but the limits away from home, which have their own place.
    pub(crate) fn to_keep(&self) -> Result<String, Error> {
        let mut kept = serde_json::to_value(self).map_err(|e| Error::Kept(e.to_string()))?;
        if let Some(kept) = kept.as_object_mut() {
            kept.remove("remoteMaxHeight");
            kept.remove("remoteMaxKbps");
        }
        Ok(kept.to_string())
    }

    /// These settings with the change made, or what is wrong with it.
    pub(crate) fn changed(mut self, change: PlaybackSettingsChange) -> Result<PlaybackSettings, Error> {
        fn put<T>(to: &mut T, value: Option<T>) {
            if let Some(value) = value {
                *to = value;
            }
        }
        let refuse = |name: &str, words: String| Err(Error::invalid(format!("/playback/{name}"), words));
        for (name, lines) in [("maxHeight", change.max_height), ("remoteMaxHeight", change.remote_max_height)] {
            if lines.is_some_and(|n| n > MAX_HEIGHT) {
                return refuse(name, format!("A height is at most {MAX_HEIGHT} lines. 0 is no limit."));
            }
        }
        for (name, rate, allowed) in [
            ("maxKbps", change.max_kbps, LIMIT_KBPS),
            ("remoteMaxKbps", change.remote_max_kbps, LIMIT_KBPS),
            ("videoMaxKbps", change.video_max_kbps, LIMIT_KBPS),
            ("audioKbps", change.audio_kbps, AUDIO_KBPS),
        ] {
            if rate.is_some_and(|n| n != 0 && !allowed.contains(&n)) {
                let (low, high) = allowed.into_inner();
                return refuse(name, format!("Choose {low} to {high} kbit/s, or 0 to leave it to the server."));
            }
        }
        if change.crf.is_some_and(|n| !CRF.contains(&n)) {
            return refuse("crf", "The constant quality is 1 to 51.".into());
        }
        if change.max_speed_percent.is_some_and(|n| !SPEED.contains(&n)) {
            return refuse(
                "maxSpeedPercent",
                "The top speed is 100 to 1600: the usual speed to sixteen times it.".into(),
            );
        }
        for (name, language) in
            [("audioLanguage", &change.audio_language), ("subtitleLanguage", &change.subtitle_language)]
        {
            let code = |l: &String| l.len() >= 2 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            if language.as_ref().is_some_and(|l| !l.is_empty() && !code(l)) {
                return refuse(name, "A language is a code such as en or pt-BR. Empty is no choice.".into());
            }
        }
        put(&mut self.low_power, change.low_power);
        put(&mut self.max_speed_percent, change.max_speed_percent);
        put(&mut self.audio_language, change.audio_language);
        put(&mut self.subtitle_language, change.subtitle_language);
        put(&mut self.direct_play, change.direct_play);
        put(&mut self.max_height, change.max_height);
        put(&mut self.max_kbps, change.max_kbps);
        put(&mut self.remote_max_height, change.remote_max_height);
        put(&mut self.remote_max_kbps, change.remote_max_kbps);
        put(&mut self.quality_mode, change.quality_mode);
        put(&mut self.quality_profile, change.quality_profile);
        put(&mut self.preset, change.preset);
        put(&mut self.crf, change.crf);
        put(&mut self.video_max_kbps, change.video_max_kbps);
        put(&mut self.audio_kbps, change.audio_kbps);
        put(&mut self.sound_codec, change.sound_codec);
        put(&mut self.video_args, change.video_args.map(|v| v.trim().to_owned()));
        put(&mut self.output_args, change.output_args.map(|v| v.trim().to_owned()));
        put(&mut self.gpu_paths_off, change.gpu_paths_off);
        Ok(self)
    }
}
