// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The playback plan: how a title reaches a device (direct, remux or transcode) and why.
//!
//! Everything here is a pure function of what the file holds ([`wms_media::MediaInfo`]), what the device says it can play
//! ([`PlaybackDevice`], the contract's shape), and what the viewer and the owner asked for ([`PlanRequest`]). There is
//! no FFmpeg, no file and no clock in this module, so every rule is a table test. The HLS worker builds its command
//! line from the [`Plan`]; the HTTP layer converts to and from the contract's types.
//!
//! Simplest first: play the file as it is; else rewrap it with the picture untouched; else convert it.

mod decide;
mod device;
mod explain;
mod language;
mod presets;
mod quality;
mod reason;
mod resume;
mod source;
mod streaming;
mod tracks;
mod versions;

#[cfg(test)]
mod tests;

pub use decide::{
    AudioAction, AudioPlan, Method, Plan, PlanRequest, SubtitleDelivery, SubtitlePlan, SubtitleWish, TrackRef,
    VideoAction, VideoPlan, VideoTarget, plan,
};
pub use device::{
    AudioSupport, ContainerSupport, DeviceOverrides, DisplaySupport, DolbyVisionProfile, HdrFormat, PlaybackDevice,
    SubtitleSupport, VideoMode, VideoSupport,
};
pub use explain::{Explanation, Load, explain_audio_file, reason_text};
pub use language::{language_from_word, language_name, normalize_language, same_language};
pub use presets::{Preset, android_tv, apple_tv_4k, apple_tv_hd, preset, presets, web_browser};
pub use quality::{
    AUDIO_RATES, Choice, Limits, QUALITY_PRESETS, QualityPreset, VIDEO_CODECS, fit_height, presets_for,
    presets_for_source, size_class, smallest, split_total_kbps,
};
pub use reason::{PlanReason, ReasonCode};
pub use resume::{RESUME_MIN_MS, ResumeKind, SavedProgress, WATCHED_RATIO, is_watched, resume_point};
pub use streaming::{
    Ladder, PlayerHints, ROBUST_SEGMENT_SEC, Rung, STANDARD_SEGMENT_SEC, StreamFrom, StreamMode, StreamPlan,
    choose_stream_mode, explain_streaming, fits_robust, hints, robust_ladder, valid_stream_mode,
};
pub use tracks::{AudioCandidate, ChosenTracks, SubtitleCandidate, choose_tracks};
pub use versions::{Candidate, Reach, best};
