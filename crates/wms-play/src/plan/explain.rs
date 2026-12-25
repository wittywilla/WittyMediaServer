// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Plain-language explanations of how a title plays and why, for the player's information. Apps show them as they are.

use serde::{Deserialize, Serialize};

use super::decide::{AudioAction, Method, SubtitleDelivery};
use super::reason::ReasonCode;
use super::source::{AudioView, Source, VideoView};

/// What it costs the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Load {
    /// It only sends the file.
    None,
    /// It copies or converts sound.
    Light,
    /// It converts the picture.
    Heavy,
}

/// How a title plays, in words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Explanation {
    /// One sentence about the whole thing.
    pub summary: String,
    /// What the file is: "HEVC 10-bit 2160p HDR10 in Matroska, DTS 5.1".
    pub source: String,
    /// What happens to the picture.
    pub picture: String,
    /// What happens to the sound.
    pub sound: String,
    /// What happens to the subtitles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitles: Option<String>,
    /// Why it isn't simpler, one sentence each.
    pub reasons: Vec<String>,
    /// What it costs the server.
    pub load: Load,
    /// How it is streamed, when that is the robust mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streaming: Option<String>,
}

/// A reason in words.
pub fn reason_text(code: ReasonCode) -> &'static str {
    match code {
        ReasonCode::Forced => "A conversion was asked for.",
        ReasonCode::DirectPlayOff => "Direct play is turned off in the server's settings.",
        ReasonCode::Container => "This player can't open this kind of file, though it may play what's inside.",
        ReasonCode::VideoCodec => "This player can't decode the picture.",
        ReasonCode::VideoTag => "This player needs HEVC labeled in a different way.",
        ReasonCode::VideoHeight => "The picture has more lines than allowed for this player or by the server.",
        ReasonCode::VideoBitrate => "The picture needs more data than this connection is allowed.",
        ReasonCode::VideoDepth => "This player can't show a picture of this color depth.",
        ReasonCode::VideoRange => "This screen doesn't show HDR, so the picture is converted to look right on it.",
        ReasonCode::Interlaced => "The picture is interlaced, and this player wouldn't deinterlace it.",
        ReasonCode::AudioCodec => "This player can't decode the sound.",
        ReasonCode::AudioChannels => "The sound has more channels than this player takes.",
        ReasonCode::AudioTrack => "This player can only change sound tracks if the server rewraps the file.",
        ReasonCode::Subtitle => {
            "These subtitles can't be shown by this player as they are, so they are sent another way or drawn into the picture."
        }
        ReasonCode::NoVideo => "This file only has sound.",
        ReasonCode::BurnSubtitle => "Subtitles drawn into the picture were asked for, to keep their styling.",
        ReasonCode::HlsVideoCodec => "This player can't take the picture as a stream without converting it.",
        ReasonCode::RemuxUnavailable => "This player doesn't take rewrapped streams.",
        ReasonCode::SplitFile => "The movie is split across files, which play as one stream.",
        ReasonCode::VideoTrack => "Another video stream of the file was chosen.",
        ReasonCode::Flatten3d => "A 3D picture is being shown in 2D.",
        ReasonCode::RemoteLimit => "The file holds more data than this server allows for viewers away from home.",
        ReasonCode::RobustStream => {
            "Robust streaming is on, and the file holds more data than this connection comfortably carries, so it's sent at steady rates the player can step down between."
        }
        ReasonCode::VideoProfile => "This player doesn't play this profile of the picture's codec.",
        ReasonCode::VideoLevel => "The picture's level is higher than this player's decoder takes.",
        ReasonCode::VideoFramerate => "The picture has a higher frame rate than this player takes at this size.",
        ReasonCode::AudioFormat => "The sound has a higher sample rate or bit depth than this player takes.",
    }
}

fn codec_name(id: &str) -> String {
    let n = match id {
        "h264" => "H.264 / AVC",
        "hevc" => "HEVC / H.265",
        "vp8" => "VP8",
        "vp9" => "VP9",
        "av1" => "AV1",
        "mpeg2video" => "MPEG-2",
        "mpeg4" => "MPEG-4",
        "vc1" => "VC-1",
        "aac" => "AAC",
        "mp3" => "MP3",
        "ac3" => "Dolby Digital",
        "eac3" => "Dolby Digital Plus",
        "dts" => "DTS and DTS-HD",
        "truehd" => "Dolby TrueHD",
        "flac" => "FLAC",
        "opus" => "Opus",
        "vorbis" => "Vorbis",
        "alac" => "Apple Lossless",
        "ape" => "Monkey's Audio",
        "midi" => "MIDI",
        "sid" => "SID",
        "opl" => "OPL",
        _ => return id.to_uppercase(),
    };
    n.to_string()
}

fn container_name(container: &str) -> String {
    let names: Vec<&str> = container.split(',').map(str::trim).collect();
    let has = |n: &str| names.contains(&n);
    let n = if has("matroska") {
        "Matroska"
    } else if has("webm") {
        "WebM"
    } else if has("mp4") || has("mov") {
        "MP4"
    } else if has("mpegts") {
        "MPEG-TS"
    } else if has("avi") {
        "AVI"
    } else if has("ape") {
        "Monkey's Audio"
    } else {
        return names.first().unwrap_or(&"").to_uppercase();
    };
    n.to_string()
}

fn channel_words(n: u32) -> String {
    match n {
        0 => String::new(),
        1 => "mono".into(),
        2 => "stereo".into(),
        6 => "5.1".into(),
        8 => "7.1".into(),
        n => format!("{n} channels"),
    }
}

fn picture_words(v: &VideoView) -> String {
    let mut parts = vec![codec_name(&v.codec)];
    if v.bit_depth > 8 {
        parts.push(format!("{}-bit", v.bit_depth));
    }
    if v.height > 0 {
        parts.push(format!("{}p", v.height));
    }
    if v.dolby_vision.is_some() {
        parts.push("Dolby Vision".into());
    } else if v.hdr.contains(&super::device::HdrFormat::Hdr10Plus) {
        parts.push("HDR10+".into());
    } else if v.hdr.contains(&super::device::HdrFormat::Hdr10) {
        parts.push("HDR10".into());
    } else if v.hdr.contains(&super::device::HdrFormat::Hlg) {
        parts.push("HLG".into());
    }
    if v.interlaced {
        parts.push("interlaced".into());
    }
    if v.stereo {
        parts.push("3D".into());
    }
    parts.join(" ")
}

/// What the explanation needs to know of a plan.
pub(super) struct ExplainInput<'a> {
    pub method: Method,
    pub reasons: &'a [ReasonCode],
    pub src: &'a Source,
    pub audio: Option<&'a AudioView>,
    pub audio_action: Option<AudioAction>,
    pub out_channels: u32,
    pub tone_map: bool,
    pub subtitle: SubtitleDelivery,
    pub streaming: Option<String>,
}

pub(super) fn explain(i: &ExplainInput) -> Explanation {
    let sound_words = match i.audio {
        Some(a) => format!("{} {}", codec_name(&a.codec), channel_words(a.channels)).trim().to_string(),
        None => "no sound".to_string(),
    };
    let has_video = i.src.video.is_some();
    let source = match &i.src.video {
        Some(v) => format!("{} in {}, {}", picture_words(v), container_name(&i.src.container), sound_words),
        None => format!("{}, {}", container_name(&i.src.container), sound_words),
    };
    let converted_sound = format!("Converted to AAC {}.", channel_words(i.out_channels));
    let copied = matches!(i.audio_action, Some(AudioAction::Copy));
    let (summary, picture, mut sound, load);
    match i.method {
        Method::Direct => {
            summary = "Playing the file as it is: your player does the work, and the server only sends it.".to_string();
            picture = "Passed on untouched.".to_string();
            sound = "Passed on untouched.".to_string();
            load = Load::None;
        }
        Method::Remux => {
            picture = "Passed on untouched, in a wrapper this player can open.".to_string();
            if copied || i.audio.is_none() {
                summary = "Rewrapping the file: nothing is converted, only the wrapper changes. This costs the server very little.".to_string();
                sound = "Passed on untouched.".to_string();
            } else {
                summary =
                    "Converting only the sound, which costs the server little. The picture is passed on untouched."
                        .to_string();
                sound = converted_sound.clone();
            }
            load = Load::Light;
        }
        Method::Transcode => {
            let mut s = "Converting the picture and sound. This is the most work for the server, so it's only done when nothing simpler would play.".to_string();
            let mut p = "Converted to H.264.".to_string();
            if !has_video {
                s = "Converting the sound.".to_string();
                p = "There's no picture in this file.".to_string();
            } else if copied {
                s = "Converting the picture. The sound is passed on untouched. This is the most work for the server, so it's only done when nothing simpler would play.".to_string();
            }
            if i.tone_map {
                p = "Converted to H.264, with HDR mapped to fit this screen.".to_string();
                if i.src.video.as_ref().is_some_and(|v| matches!(v.dolby_vision, Some((5, _)))) {
                    p = "Converted to H.264. This Dolby Vision profile has no plain HDR layer, so colors may look a little off.".to_string();
                }
            }
            summary = s;
            picture = p;
            sound = if copied { "Passed on untouched.".to_string() } else { converted_sound };
            load = if has_video { Load::Heavy } else { Load::Light };
        }
    }
    if i.audio.is_none() {
        sound = "There's no sound in this file.".to_string();
    }
    let subtitles = match i.subtitle {
        SubtitleDelivery::None => None,
        SubtitleDelivery::Embedded => Some("Drawn by the player, from inside the file."),
        SubtitleDelivery::Sidecar => Some("Sent beside the picture as text, and drawn by the player."),
        SubtitleDelivery::Hls => Some("Sent as a text track of the stream, and drawn by the player."),
        SubtitleDelivery::Burn => Some("Drawn into the picture by the server."),
    }
    .map(str::to_string);
    Explanation {
        summary,
        source,
        picture,
        sound,
        subtitles,
        reasons: i.reasons.iter().map(|r| reason_text(*r).to_string()).collect(),
        load,
        streaming: i.streaming.clone().filter(|s| !s.is_empty()),
    }
}

/// Words what happens to a sound-only file. `direct` says it plays as it is.
pub fn explain_audio_file(direct: bool, container: &str, codec: &str) -> Explanation {
    let source = format!("{} in {}", codec_name(codec), container_name(container));
    let base = |summary: &str, sound: &str, reasons: Vec<String>, load: Load| Explanation {
        summary: summary.to_string(),
        source: source.clone(),
        picture: "There's no picture in this file.".to_string(),
        sound: sound.to_string(),
        subtitles: None,
        reasons,
        load,
        streaming: None,
    };
    if direct {
        return base("Playing the file as it is.", "Passed on untouched.", vec![], Load::None);
    }
    if matches!(codec, "midi" | "sid" | "opl") {
        return base(
            "The server's synthesizer plays this file once, and keeps the sound.",
            "Made into FLAC.",
            vec!["A MIDI file holds notes rather than sound.".to_string()],
            Load::Light,
        );
    }
    base(
        "Converting the sound on the way to your player.",
        "Converted to AAC.",
        vec![reason_text(ReasonCode::AudioCodec).to_string()],
        Load::Light,
    )
}
