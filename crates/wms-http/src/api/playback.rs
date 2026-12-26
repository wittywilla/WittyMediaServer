// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Playing: how a title reaches a device. One call says what the device can play and gets the way to play; what comes
//! after is the playback's own addresses (the file, or the HLS pieces).

use std::{path::Path, sync::Arc, time::Duration};

use axum::{body::Body, response::Response};
use bytes::Bytes;
use http::{HeaderValue, header};
use wms_api::{Outcome, Problem, rt::Upload, server::PlaybackApi};
use wms_library as lib;
use wms_media::{MediaInfo, StreamInfo};
use wms_play::{
    hls::{Burn, HdrRange, HlsError, Input, LadderEntry, Meaning, Quality, Rendition, Spec, Variant},
    plan::{self, Method, PlanRequest, ResumeKind, SavedProgress, StreamMode, SubtitleDelivery, SubtitleWish},
};

use super::{
    ranged,
    stream::{UNKNOWN_SOUND, sound_type},
    *,
};
use crate::{
    App, Caller,
    play::{DISC_SEGMENT_SEC, DiscRun, Engine, Entry, How, PlayRules, Source, Stopper, Subtitle, new_id},
    watching::{self, Counting, Shown},
};

const HLS_TYPE: &str = "application/vnd.apple.mpegurl";

/// Where a playback's addresses are.
pub(crate) fn address(id: &str, rest: &str) -> String {
    format!("{}/playbacks/{id}/{rest}", witty_client_api::BASE_PATH)
}

/// What a Flash movie is sent as. The web player goes by this to draw it with its Flash player.
const FLASH_TYPE: &str = "application/x-shockwave-flash";

/// What a video file's name says it is.
pub(super) fn video_type(path: &Path) -> &'static str {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("mp4" | "m4v") => "video/mp4",
        Some("mkv") => "video/x-matroska",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("avi") => "video/x-msvideo",
        Some("ts" | "m2ts" | "mts") => "video/mp2t",
        Some("mpg" | "mpeg") => "video/mpeg",
        Some("swf") => FLASH_TYPE,
        _ => "application/octet-stream",
    }
}

fn is_text_subtitle(codec: &str) -> bool {
    matches!(codec, "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "mov_text" | "text")
}

fn track(index: usize, s: &StreamInfo, url: Option<String>) -> Track {
    let title = s.title.as_deref().unwrap_or_default();
    Track {
        sdh: s.hearing_impaired || says_sdh(title),
        commentary: s.commentary || s.audio.as_ref().is_some_and(|a| a.commentary) || says_commentary(title),
        index: i32::try_from(index).unwrap_or(i32::MAX),
        codec: s.codec.clone(),
        language: s.language.clone(),
        title: s.title.clone(),
        channels: s.audio.as_ref().and_then(|a| i32::try_from(a.channels).ok()),
        default: s.default,
        forced: s.forced,
        url: url.map(witty_client_api::Secret::new),
    }
}

/// Whether a track's title says it is for the hard of hearing. Whole words: "access" is not "CC".
pub(super) fn says_sdh(title: &str) -> bool {
    title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w.eq_ignore_ascii_case("sdh") || w.eq_ignore_ascii_case("cc"))
}

fn says_commentary(title: &str) -> bool {
    title.to_ascii_lowercase().contains("commentary")
}

/// An answer's headers for a playlist or a piece of one: never kept, since it is about one moment of one stream.
pub(super) fn text_answer(kind: &'static str, body: impl Into<Body>) -> Response {
    let mut response = Response::new(body.into());
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// What the player is to do about a conversion that couldn't give a piece.
pub(super) fn hls_problem(error: HlsError) -> Problem {
    let words = error.to_string();
    match error.meaning() {
        Meaning::Retry => busy().detail(words),
        Meaning::Over => match error {
            HlsError::NotAllowed => {
                Problem::new(StatusCode::FORBIDDEN, "screen_time", "This profile's screen time is over").detail(words)
            }
            HlsError::Ended | HlsError::Gone => {
                Problem::new(StatusCode::GONE, "ended", "This playback has ended").detail(words)
            }
            _ => Problem::not_found(),
        },
        Meaning::Failure => match error {
            HlsError::Failed { .. } => {
                tracing::warn!(target: "transcode", err = %words, "a stream couldn't be made");
                Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "unplayable", "This couldn't be played")
                    .detail("This couldn't be played. Try again or choose a lower quality. If it still fails, the file may be damaged.")
            }
            _ => Problem::internal(&words),
        },
    }
}

/// Asked too early: nothing has failed, ask again.
pub(super) fn busy() -> Problem {
    Problem::new(StatusCode::SERVICE_UNAVAILABLE, "busy", "The server is still making this part")
        .retry_after(Duration::from_secs(2))
}

/// What a stream is converted with, as a player is told it.
pub(crate) fn encoder(w: wms_play::hls::Work) -> PlaybackEncoder {
    PlaybackEncoder {
        encoder: w.encoder,
        gpu_encode: w.gpu_encode,
        gpu_decode: w.gpu_decode,
        gpu_tone_map: w.gpu_tone_map,
        hdr_left: w.hdr_left,
        running: w.running,
    }
}

fn disc_problem(e: wms_play::disc::DiscError) -> Problem {
    use wms_play::disc::DiscError;
    match e {
        DiscError::Refused(r) => protected(r.message()),
        DiscError::Invalid(_) | DiscError::Extent(_) => {
            Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "unreadable_file", "That disc can't be read")
                .detail(e.to_string())
        }
        DiscError::Ffmpeg(why) => Problem::internal(&why),
    }
}

fn unavailable() -> Problem {
    Problem::new(StatusCode::SERVICE_UNAVAILABLE, "no_ffmpeg", "This server can't convert video")
        .detail("The video converter isn't ready. Wait a minute and try again. If it still fails, ask whoever runs the server to check Settings, Repair.")
}

fn pace(p: wms_play::hls::Pace) -> PlaybackPace {
    let percent = |x: f64| (x * 100.0).round().clamp(0.0, 1_000_000.0) as i32;
    PlaybackPace {
        speed_percent: percent(p.speed),
        rate_percent: percent(p.rate),
        lead_seconds: p.lead_sec.round().clamp(0.0, 1_000_000.0) as i32,
        keeping_up: p.keeping_up,
        fastest: p.fastest,
        preparing: p.preparing,
    }
}

/// The subtitle files beside a title: where, and what they are.
pub(super) struct Beside {
    pub(super) path: std::path::PathBuf,
    pub(super) language: Option<String>,
    pub(super) title: Option<String>,
    pub(super) forced: bool,
    default: bool,
    pub(super) sdh: bool,
    commentary: bool,
}

/// The subtitle files kept in a title's `.wittyinfo`, written out for as long as the playback lasts: what converts and
/// draws subtitles reads files. One that can't be written is left out.
async fn written_out(inside: Vec<lib::InfoSubtitle>) -> (Vec<Beside>, Option<tempfile::TempDir>) {
    if inside.is_empty() {
        return (Vec::new(), None);
    }
    let made = tokio::task::spawn_blocking(move || {
        let folder = tempfile::Builder::new().prefix("wms-subtitles-").tempdir()?;
        let mut out = Vec::new();
        for (n, s) in inside.into_iter().enumerate() {
            let ext = s.name.rsplit_once('.').map_or("srt", |(_, e)| e).to_ascii_lowercase();
            let path = folder.path().join(format!("{n}.{ext}"));
            std::fs::write(&path, &s.data)?;
            out.push(Beside {
                path,
                language: s.language.clone(),
                // Called what someone named it; else by its language, like a file beside the video.
                // An empty title means none; left out, this temporary file's own name would stand in.
                title: Some(s.label.clone().unwrap_or_else(|| {
                    if s.language.as_deref().unwrap_or("").is_empty() { s.name.clone() } else { String::new() }
                })),
                forced: s.kind == "forced",
                default: false,
                sdh: s.kind == "sdh",
                commentary: s.kind == "commentary",
            });
        }
        Ok::<_, std::io::Error>((out, folder))
    })
    .await;
    match made {
        Ok(Ok((out, folder))) => (out, Some(folder)),
        Ok(Err(error)) => {
            tracing::warn!(cat = "play", %error, "subtitles in a .wittyinfo couldn't be made ready");
            (Vec::new(), None)
        }
        Err(_) => (Vec::new(), None),
    }
}

pub(super) fn beside(files: Vec<lib::SideFile>) -> Vec<Beside> {
    let text = |f: &lib::SideFile, k: &str| f.facts.get(k).and_then(|v| v.as_str()).map(str::to_owned);
    let flag = |f: &lib::SideFile, k: &str| f.facts.get(k).and_then(serde_json::Value::as_bool).unwrap_or(false);
    files
        .iter()
        .map(|f| Beside {
            path: f.path.clone(),
            language: text(f, "language"),
            title: text(f, "title"),
            forced: flag(f, "forced"),
            default: flag(f, "default"),
            sdh: false,
            commentary: false,
        })
        .collect()
}

/// A file or title the guard refused, or that can't be read.
pub(crate) fn protected(why: impl std::fmt::Display) -> Problem {
    Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "protected", "That file can't be played").detail(why.to_string())
}

/// A file that truly can't be read, with what it is and what to do about it.
fn unreadable(path: &std::path::Path, failure: &str, info: Option<&MediaInfo>) -> Problem {
    let said = wms_media::unreadable::explain(path, failure, info);
    Problem::new(StatusCode::UNPROCESSABLE_ENTITY, wms_media::unreadable::CODE, "That file can't be read")
        .detail(said.detail)
        .fix(said.fix)
}

/// What is left of the sound's share of a ladder's rate, when a step's video is sized.
const LADDER_AUDIO_KBPS: u32 = 128;

impl App {
    /// The playback at an address, if it is still good: not stopped, not left alone for too long, and the sign-in that
    /// started it still signed in.
    async fn playback(&self, id: &str) -> Result<Arc<Entry>, Problem> {
        let entry = self.playbacks.get(id)?;
        if !self.core.session_alive(entry.login).await.map_err(problem)? {
            self.playbacks.remove(id);
            return Err(Problem::not_found());
        }
        // Whatever a player asks for counts as watching, and nothing more is given once the account's time is up.
        if !entry.playing.sent() {
            self.playbacks.remove(id);
            return Err(hls_problem(HlsError::NotAllowed));
        }
        Ok(entry)
    }

    /// The playback at an address, and the session that converts the step of the ladder asked for.
    async fn hls(
        &self,
        id: &str,
        rung: Option<i32>,
    ) -> Result<(Arc<Entry>, Arc<wms_play::hls::Session>, usize), Problem> {
        let entry = self.playback(id).await?;
        if !matches!(entry.how, How::Hls) {
            return Err(Problem::not_found());
        }
        let n = entry.rung(rung).ok_or_else(Problem::not_found)?;
        // The session may have been swept after a long rest: the playback is over with it.
        let Some(session) = self.engine()?.sessions.get(&entry.sessions[n]) else {
            self.playbacks.remove(id);
            return Err(Problem::not_found());
        };
        Ok((entry, session, n))
    }

    pub(crate) fn engine(&self) -> Result<&Arc<Engine>, Problem> {
        self.engine.get().ok_or_else(unavailable)
    }

    /// The step of the ladder a call is about, for a call that only whoever started the playback may make.
    async fn own_hls(
        &self,
        caller: &Caller,
        id: &str,
    ) -> Result<(Arc<Entry>, Arc<wms_play::hls::Session>, usize), Problem> {
        let viewer = caller.viewer()?;
        let got = self.hls(id, None).await?;
        if got.0.account != viewer.account.id && !viewer.is_admin() {
            return Err(Problem::not_found());
        }
        Ok(got)
    }

    /// Tells the statistics what a playback that just started is. What can't be found out is left out.
    async fn show_stream(&self, caller: &Caller, item: i64, playback: &Playback) {
        let (Ok(viewer), Some(stream)) = (caller.viewer(), self.playbacks.stream(&playback.id)) else { return };
        let method = match playback.method {
            PlaybackMethod::Direct => watching::DIRECT,
            PlaybackMethod::Remux => watching::REMUX,
            _ => watching::TRANSCODE,
        };
        let mut shown = self.stream_facts(caller, viewer, item, playback.runtime_ms).await;
        shown.method = method;
        shown.reasons = playback.reasons.iter().map(|r| r.code.clone()).collect();
        stream.show(shown);
    }

    /// What the statistics say of a title someone plays.
    pub(super) async fn stream_facts(
        &self,
        caller: &Caller,
        viewer: &wms_core::Viewer,
        item: i64,
        runtime_ms: Option<i64>,
    ) -> Shown {
        let title = self.library.item(viewer, item).await.map(|i| i.title).unwrap_or_default();
        let files = self.library.media_files(viewer, item).await.unwrap_or_default();
        let info = files.first().and_then(|f| f.info.as_ref());
        let picture = info.and_then(|i| i.video()).and_then(|v| v.video.as_ref());
        let bytes: i64 = files.iter().map(|f| f.size).sum();
        let runtime = runtime_ms.or_else(|| info.and_then(|i| i.duration_ms)).unwrap_or(0);
        let sessions = self.core.sessions(viewer).await.unwrap_or_default();
        Shown {
            title,
            method: watching::DIRECT,
            reasons: Vec::new(),
            width: picture.map(|p| p.width),
            height: picture.map(|p| p.height),
            // Bits in a millisecond are kilobits in a second.
            file_kbps: (runtime > 0 && bytes > 0).then(|| u64::try_from(bytes * 8 / runtime).unwrap_or(0)),
            device: sessions.into_iter().find(|s| s.id == viewer.session).map(|s| s.device).unwrap_or_default(),
            home: caller.origin.home,
        }
    }

    /// The media playlist of a disc title, once FFmpeg has made its first piece.
    async fn disc_playlist(&self, entry: &Entry, run: &DiscRun) -> Result<String, Problem> {
        let wait = async {
            for _ in 0..150 {
                if let Ok(text) = tokio::fs::read_to_string(&run.playlist).await
                    && text.contains("#EXTINF")
                {
                    let name = |n: Option<u32>| {
                        n.map_or_else(
                            || "segments/init.mp4".to_owned(),
                            |n| format!("segments/{n}{}", wms_play::hls::SEGMENT_EXT),
                        )
                    };
                    return Ok(wms_play::hls::rewrite_growing(&text, name));
                }
                if run.refused().await {
                    return Err(protected(wms_guard::DISC_REFUSAL));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(busy())
        };
        tokio::select! {
            got = wait => got,
            () = entry.ended() => Err(hls_problem(HlsError::NotAllowed)),
        }
    }

    /// One piece of a disc title, once FFmpeg has finished it.
    async fn disc_segment(&self, entry: &Entry, run: &DiscRun, segment: &str) -> Result<std::path::PathBuf, Problem> {
        let name = if segment == "init.mp4" {
            wms_play::hls::INIT_NAME.to_owned()
        } else {
            let n = segment
                .strip_suffix(wms_play::hls::SEGMENT_EXT)
                .and_then(|n| n.parse::<u32>().ok())
                .ok_or_else(Problem::not_found)?;
            format!("seg{n:05}{}", wms_play::hls::SEGMENT_EXT)
        };
        let path = run.dir.join(name);
        let wait = async {
            for _ in 0..150 {
                if tokio::fs::metadata(&path).await.is_ok() {
                    return Ok(());
                }
                if run.refused().await {
                    return Err(protected(wms_guard::DISC_REFUSAL));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(busy())
        };
        tokio::select! {
            got = wait => got.map(|()| path.clone()),
            () = entry.ended() => Err(hls_problem(HlsError::NotAllowed)),
        }
    }

    /// Starts a disc folder: the biggest title of a DVD, converted as it plays.
    #[allow(clippy::too_many_arguments)]
    async fn start_disc(
        &self,
        account: i64,
        login: i64,
        path: &Path,
        plays: &str,
        runtime: Option<i64>,
        start_ms: i64,
        kind: PlaybackKind,
        playing: wms_core::Playing,
        id: String,
        (max_height, quality): (u32, Quality),
    ) -> Outcome<Playback> {
        let engine = self.engine()?;
        let folder = if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("VIDEO_TS")) {
            path.to_path_buf()
        } else {
            path.join("VIDEO_TS")
        };
        // The title sets of a DVD are VTS_nn_k.VOB; the main film is the biggest.
        let mut sets: std::collections::BTreeMap<String, Vec<(u32, String, std::path::PathBuf, u64)>> =
            std::collections::BTreeMap::new();
        let unsupported = || {
            Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "unsupported_disc", "That disc can't be played here")
                .detail("Only DVD folders play so far.")
        };
        let mut dir = tokio::fs::read_dir(&folder).await.map_err(|_| unsupported())?;
        while let Ok(Some(e)) = dir.next_entry().await {
            let name = e.file_name().to_string_lossy().to_ascii_uppercase();
            let parts: Vec<&str> = name.trim_end_matches(".VOB").split('_').collect();
            if let (["VTS", set, part], true) = (parts.as_slice(), name.ends_with(".VOB"))
                && let Ok(part) = part.parse::<u32>()
                && part >= 1
                && let Ok(meta) = e.metadata().await
            {
                sets.entry((*set).to_owned()).or_default().push((part, name.clone(), e.path(), meta.len()));
            }
        }
        let mut files = sets
            .into_values()
            .max_by_key(|f| f.iter().map(|x| x.3).sum::<u64>())
            .filter(|f| !f.is_empty())
            .ok_or_else(unsupported)?;
        files.sort_by_key(|f| f.0);
        wms_guard::check_disc(&folder).map_err(protected)?;
        let mut seconds = 0.0;
        for f in &files {
            seconds += engine.tools.probe(&f.2).await.ok().and_then(|i| i.duration_ms).unwrap_or(0) as f64 / 1000.0;
        }
        if let Some(r) = runtime.filter(|r| *r > 0) {
            seconds = r as f64 / 1000.0;
        }
        if seconds <= 0.0 {
            return Err(Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "unreadable_file", "That disc has no length"));
        }
        let media = wms_play::disc::Media {
            kind: "clip".into(),
            container: "mpeg".into(),
            files: files.iter().map(|f| f.1.clone()).collect(),
            extents: files.iter().enumerate().map(|(i, f)| [i as i64, 0, f.3 as i64]).collect(),
            video: 0xE0,
            audio_first: true,
            duration_sec: seconds,
            max_height: i64::from(max_height),
            ..wms_play::disc::Media::default()
        };
        let listed: Vec<wms_play::disc::ListedFile> =
            files.iter().map(|f| wms_play::disc::ListedFile { name: f.1.clone(), path: f.2.clone() }).collect();
        let from_seg = (start_ms.max(0) as f64 / 1000.0 / DISC_SEGMENT_SEC).floor() as u32;
        self.launch_disc(account, login, playing, &media, &listed, from_seg, path, plays, &id, quality).await?;
        Ok(Playback {
            version: None,
            id: id.clone(),
            kind,
            has_video: true,
            method: PlaybackMethod::Transcode,
            route: None,
            next: None,
            segments: Vec::new(),
            stereo3d: None,
            filters: None,
            aspect_ratio: None,
            volume_milli_db: None,
            reasons: vec![PlaybackReason {
                code: "disc".to_owned(),
                detail: "A disc is converted as it plays.".to_owned(),
            }],
            url: witty_client_api::Secret::new(address(&id, "master.m3u8")),
            mime_type: HLS_TYPE.to_owned(),
            position_ms: (f64::from(from_seg) * DISC_SEGMENT_SEC * 1000.0) as i64,
            runtime_ms: Some((seconds * 1000.0) as i64),
            audio_track: None,
            subtitle_track: None,
            audio_tracks: Vec::new(),
            subtitle_tracks: Vec::new(),
            chapters: Vec::new(),
            max_speed_percent: None,
            source: None,
            ladder: None,
        }
        .into())
    }

    /// Runs a disc title (what the module's plan names, as byte ranges of the item's files) as a playback of this server:
    /// the ranges are read through the guard's reader and FFmpeg is fed through its input pipe.
    #[allow(clippy::too_many_arguments)]
    async fn launch_disc(
        &self,
        account: i64,
        login: i64,
        playing: wms_core::Playing,
        media: &wms_play::disc::Media,
        listed: &[wms_play::disc::ListedFile],
        from_seg: u32,
        shown: &Path,
        plays: &str,
        id: &str,
        quality: Quality,
    ) -> Result<(), Problem> {
        let engine = self.engine()?;
        let work = engine.dir.join(format!("dvd-{}", id.trim_start_matches("v-")));
        let running =
            engine.disc.with_quality(quality).start(media, listed, &work, from_seg).await.map_err(disc_problem)?;
        let run = Arc::new(DiscRun::new(work, running));
        let stopper: Stopper = {
            let run = run.clone();
            Arc::new(move || {
                let run = run.clone();
                Box::pin(async move { run.stop().await })
            })
        };
        let entry = Entry::new(account, login, How::Disc(run), shown.to_path_buf(), playing).stopping(stopper);
        self.list_conversion(id, &entry, plays, "Picture and sound");
        self.playbacks.insert(id.to_owned(), entry);
        Ok(())
    }

    /// A subtitle track as WebVTT, moved `shift` seconds earlier when asked (LIB-070, LIB-071). A file beside the
    /// title is converted here, from any common text encoding, and kept for the next request; a track inside the file
    /// is made by FFmpeg.
    async fn webvtt(&self, media: &Path, sub: &Subtitle, shift: f64) -> Result<Vec<u8>, Problem> {
        if !sub.text {
            return Err(Problem::not_found());
        }
        let cannot = || {
            Problem::new(StatusCode::NOT_FOUND, "not_found", "There's nothing here")
                .detail("Those subtitles can't be read.")
        };
        let text = match &sub.source {
            Source::File(p) => self.side_vtt(p, shift).await.ok_or_else(cannot)?,
            Source::Stream(n) => {
                let key = format!("stream:{}:{}:{}", media.display(), n, shift);
                if let Some(hit) = self.subtitle_cache.get(&key) {
                    hit
                } else {
                    let raw = self.stream_vtt(media, *n).await.ok_or_else(cannot)?;
                    let moved = if shift > 0.0 { wms_scan::subtitles::shift(&raw, shift) } else { raw };
                    self.subtitle_cache.put(&key, moved)
                }
            }
        };
        Ok(text.as_bytes().to_vec())
    }

    /// A subtitle file beside the title as WebVTT, from the cache when it was warmed or asked for before.
    async fn side_vtt(&self, path: &std::path::Path, shift: f64) -> Option<std::sync::Arc<str>> {
        let meta = tokio::fs::metadata(path).await.ok()?;
        let modified =
            meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let key = format!("file:{}:{}:{}:{}", path.display(), meta.len(), modified, shift);
        if let Some(hit) = self.subtitle_cache.get(&key) {
            return Some(hit);
        }
        if meta.len() > wms_scan::subtitles::MAX_INPUT as u64 {
            return None;
        }
        let format = match path.extension()?.to_str()?.to_ascii_lowercase() {
            f if f == "webvtt" => "vtt".to_owned(),
            f if f == "ttml2" => "ttml".to_owned(),
            f => f,
        };
        let bytes = tokio::fs::read(path).await.ok()?;
        let converted = if wms_scan::subtitles::reads_itself(&format) {
            tokio::task::spawn_blocking(move || wms_scan::subtitles::convert(&format, &bytes)).await.ok()?.ok()?
        } else {
            self.other_vtt(path, &format, &bytes).await?
        };
        let moved = if shift > 0.0 { wms_scan::subtitles::shift(&converted, shift) } else { converted };
        Some(self.subtitle_cache.put(&key, moved))
    }

    /// A file of a format the server doesn't read itself (ASS and the like) as WebVTT, by FFmpeg, which is given the
    /// text as UTF-8. A Matroska file of subtitles is not text and is read as it is.
    async fn other_vtt(&self, path: &std::path::Path, format: &str, bytes: &[u8]) -> Option<String> {
        if format == "mks" {
            return self.stream_vtt(path, 0).await;
        }
        let copy = tempfile::Builder::new().suffix(&format!(".{format}")).tempfile().ok()?;
        tokio::fs::write(copy.path(), wms_scan::subtitles::normalize(bytes)).await.ok()?;
        self.stream_vtt(copy.path(), 0).await
    }

    /// A subtitle track of the file itself as WebVTT, by FFmpeg.
    async fn stream_vtt(&self, media: &std::path::Path, n: u32) -> Option<String> {
        let engine = self.engine().ok()?;
        let mut args = wms_media::proc::args(["-nostdin", "-v", "error"]);
        args.extend(wms_media::file_input(media));
        args.extend(wms_media::proc::args(["-map", &format!("0:s:{n}"), "-f", "webvtt", "-"]));
        let options = wms_media::RunOptions {
            timeout: Some(Duration::from_secs(30)),
            stdout_limit: 8 << 20,
            ..wms_media::RunOptions::default()
        };
        match wms_media::proc::run(&engine.tools.ffmpeg, &args, &options).await {
            Ok(out) if out.success() && !out.stdout.is_empty() => String::from_utf8(out.stdout).ok(),
            _ => None,
        }
    }

    /// Converts the subtitle files beside a title in the background as playback starts, so the first request for one
    /// is quick (LIB-073).
    fn warm_subtitles(&self, files: Vec<std::path::PathBuf>) {
        let app = self.clone();
        tokio::spawn(async move {
            for path in files {
                let _ = app.side_vtt(&path, 0.0).await;
            }
        });
    }

    /// What the stream `id` is made from: the file, or a list that joins the parts of a title stored in several. Every
    /// file is looked at by the guard. The list, when there is one, is for the caller to take away in the end.
    pub(super) async fn stream_input(
        &self,
        engine: &Engine,
        id: &str,
        files: &[lib::MediaFile],
        info: &MediaInfo,
    ) -> Result<(Input, Option<std::path::PathBuf>), Problem> {
        let first = files.first().ok_or_else(Problem::not_found)?;
        let checked = wms_guard::check(&first.path, Some(info)).map_err(protected)?;
        if files.len() < 2 {
            return Ok((Input::file(checked), None));
        }
        let mut text = String::from("ffconcat version 1.0\n");
        for part in files {
            let part_info = self.info_of(part).await?;
            let ok = wms_guard::check(&part.path, Some(&part_info)).map_err(protected)?;
            // A name with a line break would start a line of its own in the list FFmpeg reads.
            if ok.as_path().to_string_lossy().contains(['\n', '\r']) {
                return Err(Problem::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "unreadable_file",
                    "A part of that title has a name that can't be played",
                ));
            }
            let name = ok.as_path().to_string_lossy().replace('\\', "/").replace('\'', "'\\''");
            text.push_str(&format!("file '{name}'\n"));
        }
        let folder = engine.dir.join("lists");
        let path = folder.join(format!("{id}.ffconcat"));
        let wrote = async {
            tokio::fs::create_dir_all(&folder).await?;
            tokio::fs::write(&path, text).await
        };
        wrote.await.map_err(|e| Problem::internal(&e))?;
        Ok((Input::parts(wms_guard::check(&path, None).map_err(protected)?), Some(path)))
    }

    /// Which copy of a title a request plays. Every copy is read with the viewer's own limits, so one they may not
    /// see is never chosen.
    async fn pick_copy(&self, caller: &Caller, item: i64, body: &PlaybackRequest) -> Result<Picked, Problem> {
        let viewer = caller.viewer()?;
        let asked = self.library.item(viewer, item).await.map_err(library_problem)?;
        let main = match self.library.attached_as(viewer, item).await.map_err(library_problem)? {
            Some((main, lib::Link::Version, ..)) => main,
            _ => item,
        };
        let copies = self.library.attached_to(viewer, main, Some(lib::Link::Version)).await.map_err(library_problem)?;
        let main_runtime = match main == item {
            true => asked.runtime_ms,
            false => self.library.item(viewer, main).await.map_err(library_problem)?.runtime_ms,
        };
        let picked = |plays: i64| {
            let runtime = match plays == main {
                true => main_runtime,
                false => copies.iter().find(|c| c.id == plays).and_then(|c| c.runtime_ms),
            };
            Picked {
                plays,
                main,
                of_several: !copies.is_empty(),
                same_cut_as_main: plays != main && same_cut(main_runtime, runtime),
            }
        };
        if let Some(wanted) = body.version.as_deref() {
            let wanted = number(wanted)?;
            if wanted != main && !copies.iter().any(|c| c.id == wanted) {
                return Err(Problem::not_found());
            }
            return Ok(picked(wanted));
        }
        // A copy asked for by its own id is a choice already. A disc a module plays keeps its menus.
        if item != main
            || copies.is_empty()
            || self.library.item_modules(main).await.map_err(library_problem)?.play_route.is_some()
        {
            return Ok(picked(item));
        }

        let device = device_of(body)?;
        let settings = self.core.settings().await.map_err(problem)?;
        let theirs = self.core.my_stream_limits(viewer).await.map_err(problem)?;
        let rules = PlayRules::of(&settings).held_to(theirs);
        let choice = self.streaming_choice(caller, body.quality.as_deref()).await?;
        let away = !caller.origin.home;
        let allowed = rules.limits_for(away);
        let number_of = |n: Option<i32>| n.and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        let screen = device.display.as_ref().and_then(|d| match (d.width, d.height) {
            (Some(w), Some(h)) => Some(w.min(h)),
            (_, h) => h,
        });
        let smallest = plan::smallest;
        let reach = plan::Reach {
            lines: smallest(
                smallest(number_of(body.screen_height), screen.unwrap_or(0)),
                smallest(choice.max_height, allowed.max_height),
            ),
            // Four fifths of what the connection carried in the test: it is shared with everything else.
            kbps: smallest(
                smallest(allowed.max_kbps, choice.max_kbps),
                smallest(number_of(body.max_bitrate_kbps), number_of(body.measured_kbps) / 5 * 4),
            ),
        };
        let request = PlanRequest {
            max_bitrate_kbps: body.max_bitrate_kbps.and_then(|k| u32::try_from(k).ok()),
            choice,
            limits: rules.limits,
            remote_limits: rules.remote_limits,
            remote: away,
            allow_direct: rules.allow_direct,
            ..PlanRequest::default()
        };
        // Another cut, such as a longer one, plays only when someone asks for it.
        let others = copies.iter().filter(|c| same_cut(main_runtime, c.runtime_ms)).map(|c| c.id);
        let (mut ids, mut candidates) = (Vec::new(), Vec::new());
        for id in std::iter::once(main).chain(others) {
            let files = self.library.media_files(viewer, id).await.map_err(library_problem)?;
            // A file that is gone, or can't be read, is no choice.
            let Some(file) = files.first().filter(|f| f.path.is_file()) else { continue };
            let Ok(info) = self.info_of(file).await else { continue };
            candidates.push(plan::Candidate::of(&info, &device, &request));
            ids.push(id);
        }
        let best = plan::best(&candidates, reach).and_then(|at| ids.get(at).copied());
        Ok(picked(best.unwrap_or(main)))
    }

    /// What a file holds, from the scan or, when the scan never read it, from FFmpeg now.
    pub(super) async fn info_of(&self, file: &lib::MediaFile) -> Result<MediaInfo, Problem> {
        let mut info = match &file.info {
            Some(info) => info.clone(),
            None => {
                let engine = self.engine()?;
                engine.tools.probe(&file.path).await.map_err(|e| unreadable(&file.path, &e.to_string(), None))?
            }
        };
        wms_media::webm::settle(&mut info, &file.path);
        Ok(info)
    }
}

/// The copy a request plays.
struct Picked {
    plays: i64,
    /// The title lists show, which is `plays` itself for one with a single copy.
    main: i64,
    of_several: bool,
    /// It is another file of the main title's own cut.
    same_cut_as_main: bool,
}

/// Whether two copies run the same length, give or take a fiftieth (at least a minute). One of unknown length is taken
/// to be the same.
fn same_cut(a: Option<i64>, b: Option<i64>) -> bool {
    a.zip(b).is_none_or(|(a, b)| (a - b).abs() <= (a / 50).max(60_000))
}

/// The hardware encoders a stream may use: `have` narrowed by the owner's setting, which is `auto` or a list, best first.
pub(super) fn allowed_hardware(setting: &str, have: &[String]) -> Vec<String> {
    if setting.trim() == "auto" {
        return have.to_vec();
    }
    setting.split(',').filter_map(|name| have.iter().find(|h| *h == name.trim())).cloned().collect()
}

/// What is done to a converted picture before it is sized: deinterlacing, then one eye of a 3D picture when asked for.
pub(super) fn picture_filter(v: &wms_media::VideoFacts, flatten: bool) -> Option<String> {
    let deinterlace = v.interlaced.then_some("bwdif=mode=send_frame:parity=auto:deint=interlaced");
    let one_eye = v.stereo.filter(|_| flatten).and_then(|m| wms_media::flatten_filter(m, v.width, v.height));
    let chain: Vec<&str> = deinterlace.into_iter().chain(one_eye).collect();
    (!chain.is_empty()).then(|| chain.join(","))
}

/// The CODECS and VIDEO-RANGE the master playlist gives for a stream of `height` lines (LIB2-038). A codec is named only
/// when it is certain: a wrong name makes a player refuse a stream that would have played.
fn variant_names(info: &MediaInfo, chosen: &plan::Plan, height: u32) -> (String, String) {
    let Some(video) = &chosen.video else {
        let aac = chosen.audio.as_ref().is_some_and(|a| a.codec == "aac");
        return (if aac { "mp4a.40.2".to_owned() } else { String::new() }, String::new());
    };
    let sound = chosen.audio.as_ref().map(|a| match a.codec.as_str() {
        "aac" => Some("mp4a.40.2"),
        "ac3" => Some("ac-3"),
        "eac3" => Some("ec-3"),
        "mp3" => Some("mp4a.40.34"),
        _ => None,
    });
    let (picture, range) = if let Some(to) = &video.target {
        let range = match to.hdr {
            None => "SDR",
            Some(plan::HdrFormat::Hlg) => "HLG",
            Some(_) => "PQ",
        };
        // H.264 High at a level that covers what is made. Claiming a little more than the encoder uses is safe.
        let level = if height > 1080 { "avc1.640033" } else { "avc1.640028" };
        ((to.codec == "h264").then(|| level.to_owned()), range)
    } else {
        let stream = info.video();
        let range = match stream.map(wms_media::picture_range) {
            Some(wms_media::PictureRange::Hdr10 | wms_media::PictureRange::Dv5) => "PQ",
            Some(wms_media::PictureRange::Hlg) => "HLG",
            _ => "SDR",
        };
        (stream.and_then(copied_picture_name), range)
    };
    let codecs = match (picture, sound) {
        (Some(v), None) => v,
        (Some(v), Some(Some(a))) => format!("{v},{a}"),
        // Half a list would be wrong: name nothing.
        _ => String::new(),
    };
    (codecs, range.to_owned())
}

/// The RFC 6381 name of a picture that is passed on as it is.
fn copied_picture_name(s: &StreamInfo) -> Option<String> {
    let level = s.level.filter(|l| *l > 0)?;
    let profile = s.profile.as_deref()?;
    match s.codec.as_str() {
        "h264" => {
            let (idc, constraint) = match profile {
                "Constrained Baseline" => (0x42, 0x40),
                "Baseline" => (0x42, 0),
                "Main" => (0x4d, 0),
                "High" => (0x64, 0),
                _ => return None,
            };
            Some(format!("avc1.{idc:02x}{constraint:02x}{level:02x}"))
        }
        "hevc" => match profile {
            "Main" => Some(format!("hvc1.1.6.L{level}.B0")),
            "Main 10" => Some(format!("hvc1.2.4.L{level}.B0")),
            _ => None,
        },
        _ => None,
    }
}

impl PlaybackApi for App {
    async fn get_canvas(&self, caller: Caller, item_id: String) -> Outcome<Canvas> {
        self.canvas_info(caller, item_id).await
    }

    async fn make_canvas(&self, caller: Caller, item_id: String, body: CanvasRequest) -> Outcome<Task> {
        self.canvas_make(caller, item_id, body).await
    }

    async fn delete_canvas(&self, caller: Caller, item_id: String) -> Outcome<()> {
        self.canvas_delete(caller, item_id).await
    }

    async fn upload_canvas(&self, caller: Caller, item_id: String, body: Upload) -> Outcome<Canvas> {
        self.canvas_upload(caller, item_id, body).await
    }

    async fn cut_canvas_from_upload(
        &self,
        caller: Caller,
        item_id: String,
        query: CutCanvasFromUploadQuery,
        body: Upload,
    ) -> Outcome<Task> {
        self.canvas_cut_upload(caller, item_id, query, body).await
    }

    async fn set_canvas_loop(&self, caller: Caller, item_id: String, body: CanvasLoop) -> Outcome<Canvas> {
        self.canvas_loop_set(caller, item_id, Some(body)).await
    }

    async fn clear_canvas_loop(&self, caller: Caller, item_id: String) -> Outcome<Canvas> {
        self.canvas_loop_set(caller, item_id, None).await
    }

    async fn get_markers(&self, caller: Caller, item_id: String) -> Outcome<ItemMarkers> {
        self.markers_answer(&caller, &item_id).await
    }

    async fn set_markers(&self, caller: Caller, item_id: String, body: MarkersEdit) -> Outcome<ItemMarkers> {
        self.markers_set(&caller, &item_id, body.segments).await
    }

    async fn reset_markers(&self, caller: Caller, item_id: String) -> Outcome<ItemMarkers> {
        self.markers_set(&caller, &item_id, Vec::new()).await
    }

    async fn get_canvas_file(&self, caller: Caller, item_id: String) -> Outcome<Response> {
        self.canvas_file_answer(caller, item_id).await
    }

    async fn start_playback(&self, caller: Caller, item_id: String, body: PlaybackRequest) -> Outcome<Playback> {
        let collection = body.collection.as_deref().map(number).transpose()?;
        let viewer = caller.viewer()?.clone();
        let item = number(&item_id)?;
        // Of a title with more than one copy, the one asked for, else the one that suits this device.
        let copy = self.pick_copy(&caller, item, &body).await?;
        // What the title's own .wittyinfo says: where to start the first time, its scenes, its filters.
        let reads = caller.reads(&self.core);
        let mut info = self.library.wittyinfo_playback_in(copy.plays, &reads).await.map_err(library_problem)?;
        // A copy of the same cut with no filters of its own keeps the main title's: choosing a sharper file never
        // drops them.
        if copy.same_cut_as_main && info.filters.is_empty() {
            info.filters =
                self.library.wittyinfo_playback_in(copy.main, &reads).await.map_err(library_problem)?.filters;
        }
        let mut playback = self
            .start_one(
                caller.clone(),
                copy.plays.to_string(),
                body,
                info.start_at_ms,
                (FilePrefs::of(&info), info.subtitles.clone()),
            )
            .await?
            .into_value();
        self.playbacks.judged(&self.core, &viewer, &playback.id).await?;
        let length = playback.runtime_ms.and_then(|ms| u64::try_from(ms).ok()).map(Duration::from_millis);
        match self.begin_lent(&viewer, item, length).await {
            Ok(Some(lending)) => {
                self.playbacks.lend(&playback.id, lending);
                // Taken back at this very moment, nothing would end it any more.
                let lent = self.core.lendings(viewer.account.id).await.map_err(problem)?;
                if !lent.iter().any(|t| t.id == lending) {
                    self.playbacks.end(&playback.id);
                    return Err(Problem::not_found());
                }
            }
            Ok(None) => {}
            Err(over) => {
                self.playbacks.end(&playback.id);
                return Err(over);
            }
        }
        self.show_stream(&caller, copy.plays, &playback).await;
        playback.version = copy.of_several.then(|| copy.plays.to_string());
        let settings = self.core.settings().await.map_err(problem)?;
        playback.max_speed_percent = i32::try_from(settings.playback.max_speed_percent).ok();
        // The stretches the title has marked: its intro, the credits and so on, from the most trusted source of each.
        let mut merged =
            self.library.merged_markers(copy.plays, &info, playback.runtime_ms).await.map_err(library_problem)?;
        if copy.same_cut_as_main && merged.segments.is_empty() {
            merged =
                self.library.merged_markers(copy.main, &info, playback.runtime_ms).await.map_err(library_problem)?;
        }
        playback.segments = merged.segments.iter().map(super::markers::segment).collect();
        let credits = merged.one(wms_scan::markers::Kind::Credits).map(|m| m.start_ms);
        playback.filters = Some(
            info.filters
                .iter()
                .map(|f| PlaybackFilter {
                    category: f.category.clone(),
                    severity: i32::try_from(f.severity).unwrap_or(0),
                    start_ms: f.start_ms,
                    end_ms: f.end_ms,
                    action: f.action.clone(),
                    label: (!f.label.is_empty()).then(|| f.label.clone()),
                })
                .collect(),
        );
        playback.aspect_ratio = (!info.aspect_ratio.is_empty()).then(|| info.aspect_ratio.clone());
        playback.volume_milli_db = info.volume_db.map(|db| (db * 1000.0).round().clamp(-60_000.0, 60_000.0) as i32);
        playback.chapters = self
            .title_chapters(
                copy.plays,
                &info,
                std::mem::take(&mut playback.chapters),
                playback.runtime_ms,
                playback.has_video,
            )
            .await?;
        // What plays after it, so a player can offer it before this one ends.
        // A queue holds the main title.
        if let Some(next) =
            self.library.next_for(&viewer, viewer.session, copy.main, collection).await.map_err(library_problem)?
        {
            let told = self.told_modules(&viewer);
            let (module, module_kind) = super::items::by_module(next.module, next.module_kind, told.as_deref());
            playback.next = Some(NextUp {
                entry_id: next.entry_id.map(|e| e.to_string()),
                item_id: next.item_id.to_string(),
                title: next.title,
                subtitle: next.subtitle,
                picture: next.picture,
                kind: super::items::kind(next.kind),
                module,
                module_kind,
                reason: match next.reason {
                    lib::Reason::Queue => NextReason::Queue,
                    lib::Reason::Episode => NextReason::Episode,
                    lib::Reason::Album => NextReason::Album,
                    lib::Reason::Collection => NextReason::Collection,
                },
                autoplay: next.autoplay,
                countdown_sec: i32::try_from(next.countdown_sec).unwrap_or(i32::MAX),
                show_at_ms: credits,
            });
        }
        Ok(playback.into())
    }

    async fn get_title_tracks(&self, caller: Caller, item_id: String) -> Outcome<TitleTracks> {
        let (item, files, said) = self.title_looked_at(&caller, &item_id).await?;
        let viewer = caller.viewer()?;
        let (mut audio_tracks, mut subtitle_tracks, mut own, mut runtime, mut has_video) =
            (Vec::new(), Vec::new(), Vec::new(), item.runtime_ms, false);
        // A disc's folder and a title without a file have no tracks to read here.
        if let Some(file) = files.first().filter(|f| !f.path.is_dir() && !wms_midi::is_midi_name(&f.path)) {
            let mut info = self.info_of(file).await?;
            let song = item.kind == lib::ItemKind::Track;
            if song {
                info.streams.retain(|s| s.kind != wms_media::StreamKind::Video);
            }
            let found = self.title_subtitles(viewer, item.id, &mut info, &file.path, said.subtitles.clone()).await?;
            let embedded: Vec<&StreamInfo> = info.subtitles().collect();
            let url = |n: usize| format!("{}/items/{}/subtitles/{n}.vtt", witty_client_api::BASE_PATH, item.id);
            subtitle_tracks = subtitle_list(&embedded, &found.sides, &found.real, url).1;
            audio_tracks = info.audio().enumerate().map(|(n, s)| track(n, s, None)).collect();
            own = chapters(Some(&info));
            runtime = runtime.or(info.duration_ms);
            has_video = !song && info.video().is_some();
        }
        let chapters = self.title_chapters(item.id, &said, own, runtime, has_video).await?;
        Ok(TitleTracks { audio_tracks, subtitle_tracks, chapters }.into())
    }

    async fn get_title_subtitles(&self, caller: Caller, item_id: String, file: String) -> Outcome<Response> {
        let (item, files, said) = self.title_looked_at(&caller, &item_id).await?;
        let viewer = caller.viewer()?;
        let n: usize = file.strip_suffix(".vtt").and_then(|n| n.parse().ok()).ok_or_else(Problem::not_found)?;
        let media = files.first().filter(|f| !f.path.is_dir()).ok_or_else(Problem::not_found)?;
        let mut info = self.info_of(media).await?;
        // What was written out from a `.wittyinfo` stays until the text is read.
        let found = self.title_subtitles(viewer, item.id, &mut info, &media.path, said.subtitles).await?;
        let embedded: Vec<&StreamInfo> = info.subtitles().collect();
        let (subtitles, _) = subtitle_list(&embedded, &found.sides, &found.real, |_| String::new());
        let wanted = subtitles.get(n).ok_or_else(Problem::not_found)?;
        let vtt = self.webvtt(&media.path, wanted, 0.0).await?;
        drop(found.scratch);
        let mut response = text_answer("text/vtt; charset=utf-8", vtt);
        response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
        Ok(response.into())
    }

    async fn check_original_playable(
        &self,
        caller: Caller,
        item_id: String,
        body: OriginalPlayableRequest,
    ) -> Outcome<OriginalPlayable> {
        let (item, files, _) = self.title_looked_at(&caller, &item_id).await?;
        let yes = |can_play: bool| OriginalPlayable { can_play, reasons: Vec::new() };
        // An episode with no file here is handed out as startPlayback finds it can be.
        if let Some(source) = self.far_episode(item.id, &files).await? {
            return Ok(yes(App::far_sound(&source).is_some()).into());
        }
        let file = files.first().ok_or_else(Problem::not_found)?;
        // A disc's folder is no file a device can be handed.
        if file.path.is_dir() {
            return Ok(yes(false).into());
        }
        // A MIDI song or a tune is handed out as the sound made of it, as startPlayback sends it.
        if crate::midi::is_made(&file.path) {
            return Ok(yes(true).into());
        }
        let song = item.kind == lib::ItemKind::Track;
        let mut info = match self.info_of(file).await {
            Ok(info) => info,
            // As in startPlayback: a song nobody can look into, but named as sound, goes as it is.
            Err(_) if song && sound_type(&file.path) != UNKNOWN_SOUND => return Ok(yes(true).into()),
            Err(problem) => return Err(problem),
        };
        if song {
            info.streams.retain(|s| s.kind != wms_media::StreamKind::Video);
        }
        let device: Option<plan::PlaybackDevice> = same(&body.device);
        let device = device
            .ok_or_else(|| {
                Problem::new(StatusCode::BAD_REQUEST, "invalid", "The device can't be read").field("/device")
            })?
            .cleaned();
        // The device's abilities alone: no limits of a connection, and no subtitles drawn into the picture.
        let request = PlanRequest {
            song,
            subtitle: SubtitleWish::Off,
            file_parts: u32::try_from(files.len()).unwrap_or(1),
            ..PlanRequest::default()
        };
        let chosen = plan::plan(&info, &device, &request);
        let words = caller.words(&self.core);
        let reasons = chosen
            .reasons
            .iter()
            .map(|r| PlaybackReason { code: r.code.as_str().to_owned(), detail: words.say(&r.detail).into_owned() })
            .collect();
        Ok(OriginalPlayable { can_play: chosen.method == Method::Direct, reasons }.into())
    }

    async fn stop_playback(&self, caller: Caller, playback_id: String, query: StopPlaybackQuery) -> Outcome<()> {
        let viewer = caller.viewer()?;
        if self.stop_module_play(&caller, &playback_id)? {
            return Ok(().into());
        }
        let entry = self.playback(&playback_id).await?;
        if entry.account != viewer.account.id && !viewer.is_admin() {
            return Err(Problem::not_found());
        }
        if let (Some(engine), How::Hls) = (self.engine.get(), &entry.how) {
            let key = viewer.account.id.to_string();
            if query.gone == Some(true) {
                // A page going away: another may open the same playback in a moment, so wait before ending it.
                for id in &entry.sessions {
                    engine.sessions.leave_soon(id, &key);
                }
                return Ok(().into());
            }
            for id in &entry.sessions {
                engine.sessions.stop(id).await;
            }
        }
        if let How::Disc(run) = &entry.how {
            run.stop().await;
        }
        self.playbacks.remove(&playback_id);
        Ok(().into())
    }

    async fn get_playback_file(&self, caller: Caller, playback_id: String) -> Outcome<Response> {
        let entry = self.playback(&playback_id).await?;
        let hold = ranged::Hold {
            login: Some((self.core.clone(), entry.login)),
            cut: Some(entry.cut.subscribe()),
            touch: Some(entry.used.clone()),
            counting: entry.stream.as_ref().map(Counting::new),
        };
        if let How::Far(sound) = &entry.how {
            let playing = entry.playing.clone();
            return Ok(ranged::serve_far(&self.podcasts, sound, caller.range(), playing, hold).await?.into());
        }
        let How::Direct { path, mime, no_places } = &entry.how else { return Err(Problem::not_found()) };
        let (path, mime, written) = self.plays_for(!no_places, path.clone(), mime).await?;
        Ok(ranged::serve_written(&path, mime, caller.range(), Some(entry.playing.clone()), Some(hold), written)
            .await?
            .into())
    }

    async fn get_playback_master(&self, _: Caller, playback_id: String) -> Outcome<Response> {
        let entry = self.playback(&playback_id).await?;
        if matches!(entry.how, How::Disc(_)) {
            let text = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-STREAM-INF:BANDWIDTH=4000000\nplaylist.m3u8\n";
            return Ok(text_answer(HLS_TYPE, text).into());
        }
        let (entry, session, _) = self.hls(&playback_id, None).await?;
        session.see(&entry.account.to_string());
        let subs = |i: usize| format!("subtitles/{}.m3u8", entry.renditions.get(i).copied().unwrap_or(i));
        let text = if entry.sessions.len() > 1 {
            // The step to start at first: a player starts at the first one listed.
            let order = std::iter::once(entry.start).chain((0..entry.sessions.len()).filter(|k| *k != entry.start));
            let engine = self.engine()?;
            let steps: Vec<LadderEntry> = order
                .filter_map(|k| {
                    let variant = engine.sessions.get(&entry.sessions[k])?.spec().variant.clone().unwrap_or_default();
                    Some(LadderEntry { media: format!("playlist.m3u8?rung={k}"), variant })
                })
                .collect();
            session.ladder_playlist(&steps, subs)
        } else {
            session.master_playlist("playlist.m3u8", subs)
        };
        Ok(text_answer(HLS_TYPE, text).into())
    }

    async fn get_playback_playlist(
        &self,
        _: Caller,
        playback_id: String,
        query: GetPlaybackPlaylistQuery,
    ) -> Outcome<Response> {
        let entry = self.playback(&playback_id).await?;
        if let How::Disc(run) = &entry.how {
            return Ok(text_answer(HLS_TYPE, self.disc_playlist(&entry, run).await?).into());
        }
        let (entry, session, rung) = self.hls(&playback_id, query.rung).await?;
        session.see(&entry.account.to_string());
        let ladder = entry.sessions.len() > 1;
        let piece = |n: u32| {
            let name = format!("segments/{n}{}", wms_play::hls::SEGMENT_EXT);
            if ladder { format!("{name}?rung={rung}") } else { name }
        };
        let init = if ladder { format!("segments/init.mp4?rung={rung}") } else { "segments/init.mp4".to_owned() };
        let text = if session.spec().growing {
            let name = |n: Option<u32>| n.map_or_else(|| init.clone(), piece);
            tokio::select! {
                text = session.growing_playlist(name) => text.map_err(hls_problem)?,
                () = entry.ended() => return Err(hls_problem(HlsError::NotAllowed)),
            }
        } else {
            session.playlist(&init, piece)
        };
        Ok(text_answer(HLS_TYPE, text).into())
    }

    async fn get_playback_segment(
        &self,
        caller: Caller,
        playback_id: String,
        segment: String,
        query: GetPlaybackSegmentQuery,
    ) -> Outcome<Response> {
        let entry = self.playback(&playback_id).await?;
        if let How::Disc(run) = &entry.how {
            let path = self.disc_segment(&entry, run, &segment).await?;
            let mut response =
                ranged::serve(&path, "video/mp4", caller.range(), None, ranged::Hold::counting(entry.stream.as_ref()))
                    .await?;
            response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            return Ok(response.into());
        }
        let (entry, session, _) = self.hls(&playback_id, query.rung).await?;
        session.see(&entry.account.to_string());
        let wait = async {
            if segment == "init.mp4" {
                if !session.spec().growing {
                    session.warm().await;
                }
                return session.init_segment().await;
            }
            let number = segment.strip_suffix(wms_play::hls::SEGMENT_EXT).or_else(|| segment.strip_suffix(".ts"));
            let n = number.and_then(|n| n.parse::<u32>().ok()).ok_or(HlsError::OutOfRange)?;
            session.segment(n).await
        };
        let path = tokio::select! {
            path = wait => path.map_err(|error| {
                // What the player was told instead of its piece. A failure says more where it is turned into an answer.
                if !matches!(error, HlsError::Failed { .. }) {
                    tracing::info!(target: "transcode", session = %session.log_session(), segment = %segment, err = %error, "a piece was not given");
                }
                hls_problem(error)
            })?,
            () = entry.ended() => return Err(hls_problem(HlsError::NotAllowed)),
        };
        let mut response =
            ranged::serve(&path, "video/mp4", caller.range(), None, ranged::Hold::counting(entry.stream.as_ref()))
                .await?;
        response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        Ok(response.into())
    }

    async fn get_playback_subtitles(
        &self,
        _: Caller,
        playback_id: String,
        file: String,
        query: GetPlaybackSubtitlesQuery,
    ) -> Outcome<Response> {
        let entry = self.playback(&playback_id).await?;
        let (stem, kind) = file.rsplit_once('.').ok_or_else(Problem::not_found)?;
        let n: usize = stem.parse().map_err(|_| Problem::not_found())?;
        let sub = entry.subtitles.get(n).ok_or_else(Problem::not_found)?;
        match kind {
            "vtt" => {
                let shift = f64::from(query.shift_ms.unwrap_or(0).max(0)) / 1000.0;
                let vtt = self.webvtt(&entry.media, sub, shift).await?;
                let mut response = text_answer("text/vtt; charset=utf-8", vtt);
                response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
                Ok(response.into())
            }
            "m3u8" => {
                let (_, session, _) = self.hls(&playback_id, None).await?;
                Ok(text_answer(HLS_TYPE, session.subtitle_playlist(&format!("{n}.vtt"))).into())
            }
            _ => Err(Problem::not_found()),
        }
    }

    async fn set_playback_rate(
        &self,
        caller: Caller,
        playback_id: String,
        body: PlaybackRate,
    ) -> Outcome<PlaybackPace> {
        let (_, session, _) = self.own_hls(&caller, &playback_id).await?;
        session.set_rate(f64::from(body.rate_percent) / 100.0);
        Ok(pace(session.pace()).into())
    }

    async fn get_playback_work(&self, caller: Caller, playback_id: String) -> Outcome<PlaybackWork> {
        let (_, session, _) = self.own_hls(&caller, &playback_id).await?;
        Ok(PlaybackWork { work: encoder(session.work()), pace: pace(session.pace()) }.into())
    }

    async fn list_playback_profiles(&self, _: Caller) -> Outcome<PlaybackProfiles> {
        let profiles = plan::presets()
            .into_iter()
            .filter_map(|p| {
                Some(PlaybackProfile { id: p.id.to_owned(), name: p.name.to_owned(), device: same(&p.device)? })
            })
            .collect();
        let qualities = plan::QUALITY_PRESETS
            .iter()
            .map(|q| PictureQuality {
                name: q.name.into(),
                height: i32::try_from(q.height).unwrap_or(i32::MAX),
                kbps: i32::try_from(q.kbps).unwrap_or(i32::MAX),
            })
            .collect();
        Ok(PlaybackProfiles { profiles, qualities }.into())
    }

    async fn get_speed_test(&self, _: Caller, query: GetSpeedTestQuery) -> Outcome<Response> {
        const CHUNK: usize = 64 * 1024;
        static ZEROS: [u8; CHUNK] = [0; CHUNK];
        let total = u64::try_from(query.kb.unwrap_or(512)).unwrap_or(512) * 1024;
        let body = futures_util::stream::unfold(total, |left| async move {
            if left == 0 {
                return None;
            }
            let n = usize::try_from(left).unwrap_or(CHUNK).min(CHUNK);
            Some((Ok::<_, std::io::Error>(Bytes::from_static(&ZEROS[..n])), left - n as u64))
        });
        let mut response = Response::new(Body::from_stream(futures_util::StreamExt::fuse(body)));
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(total));
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        // Zeros would shrink to nothing, and that would measure nothing.
        Ok(response.into())
    }
}

/// How the picture is packed when it is a 3D one, as the file says.
fn stereo(info: Option<&MediaInfo>) -> Option<Stereo3d> {
    match info?.video()?.video.as_ref()?.stereo? {
        wms_media::Stereo3d::SideBySide => Some(Stereo3d::Sbs),
        wms_media::Stereo3d::TopBottom => Some(Stereo3d::Tab),
        wms_media::Stereo3d::MultiView => Some(Stereo3d::Mvc),
    }
}

fn chapters(info: Option<&MediaInfo>) -> Vec<PlaybackChapter> {
    info.map(|i| {
        i.chapters
            .iter()
            .map(|c| PlaybackChapter {
                start_ms: c.start_ms,
                end_ms: c.end_ms,
                title: c.title.clone(),
                thumbnail_ms: Some(c.start_ms),
                picture: None,
            })
            .collect()
    })
    .unwrap_or_default()
}

/// A disc title that is playing: where to fetch it, like any other playback.
#[derive(Debug, Clone)]
pub struct StartedDisc {
    /// The playback's id, which stops it (`DELETE /playbacks/{id}`) for whoever started it.
    pub id: String,
    /// The master playlist's address, relative to the server's own.
    pub url: String,
}

impl App {
    /// Stops what `start_disc_plan` started for this sign-in.
    pub async fn stop_stream(&self, session: i64, id: &str) {
        let Ok(entry) = self.playbacks.get(id) else { return };
        if entry.login != session {
            return;
        }
        if let How::Disc(run) = &entry.how {
            run.stop().await;
        }
        self.playbacks.remove(id);
    }

    /// Starts the title a disc module's plan names. This is the host's side of a module's `transcode` call: `media` is the
    /// plan, `listed` the item's files as the host lists them, and `start_sec` where to begin. It runs as a playback of
    /// the sign-in (`viewer`) that asked, with every rule of the others: an address nobody can guess, ended with the
    /// sign-in, the playback and the account's screen time, and counted as playing.
    ///
    /// # Errors
    /// A [`Problem`] when the plan is not valid or its title is encrypted, when the account's time is up, or when this
    /// server can't convert video.
    pub async fn start_disc_plan(
        &self,
        viewer: &wms_core::Viewer,
        media: &wms_play::disc::Media,
        listed: &[wms_play::disc::ListedFile],
        start_sec: f64,
    ) -> Result<StartedDisc, Problem> {
        let playing = self.core.start_playing(viewer).await.map_err(problem)?;
        let id = new_id()?;
        let from_seg = (start_sec.max(0.0) / DISC_SEGMENT_SEC).floor() as u32;
        let shown = listed.first().map(|f| f.path.clone()).unwrap_or_default();
        // Where the viewer is isn't known here, so only the limits for everyone hold.
        let theirs = self.core.my_stream_limits(viewer).await.map_err(problem)?;
        let rules = PlayRules::of(&self.core.settings().await.map_err(problem)?).held_to(theirs);
        let asked = plan::Limits { max_height: u32::try_from(media.max_height).unwrap_or(0), max_kbps: 0 };
        let (height, quality) = rules.for_disc(false, asked);
        let media = rules.disc_media(media, height);
        let (login, account) = (viewer.session, viewer.account.id);
        self.launch_disc(account, login, playing, &media, listed, from_seg, &shown, "a disc", &id, quality).await?;
        self.playbacks.judged(&self.core, viewer, &id).await?;
        let url = address(&id, "master.m3u8");
        Ok(StartedDisc { id, url })
    }
}

impl App {
    /// Whether a song's file is sent as it is. One nobody could look into is, as there is nothing to go by.
    fn goes_as_it_is(&self, info: Option<&wms_media::MediaInfo>, body: &PlaybackRequest) -> Result<bool, Problem> {
        let Some(info) = info else { return Ok(true) };
        let request =
            PlanRequest { song: true, force_transcode: body.force_transcode == Some(true), ..PlanRequest::default() };
        Ok(plan::plan(info, &device_of(body)?, &request).method == Method::Direct)
    }

    /// The scenes of the title's own file stand in for the video's chapters when it has some; otherwise the video's,
    /// and failing those what its `.wittyinfo` lists. A video's chapters each have a still.
    async fn title_chapters(
        &self,
        item: i64,
        info: &lib::InfoPlayback,
        own: Vec<PlaybackChapter>,
        runtime_ms: Option<i64>,
        has_video: bool,
    ) -> Result<Vec<PlaybackChapter>, Problem> {
        let end = runtime_ms.unwrap_or(0);
        let mut chapters: Vec<PlaybackChapter> = if !info.scenes.is_empty() {
            info.scenes
                .iter()
                .enumerate()
                .map(|(n, s)| PlaybackChapter {
                    start_ms: s.start_ms,
                    end_ms: info.scenes.get(n + 1).map_or(end.max(s.start_ms), |next| next.start_ms),
                    title: (!s.title.is_empty()).then(|| s.title.clone()),
                    thumbnail_ms: Some(s.thumbnail_ms.unwrap_or(s.start_ms)),
                    picture: None,
                })
                .collect()
        } else if own.is_empty() {
            let file = self.library.info_chapters(item).await.map_err(library_problem)?;
            file.iter()
                .enumerate()
                .map(|(n, c)| {
                    let start = (c.start_sec * 1000.0) as i64;
                    PlaybackChapter {
                        start_ms: start,
                        end_ms: file.get(n + 1).map_or(end.max(start), |next| (next.start_sec * 1000.0) as i64),
                        title: (!c.title.is_empty()).then(|| c.title.clone()),
                        thumbnail_ms: Some(start),
                        picture: None,
                    }
                })
                .collect()
        } else {
            own
        };
        // Each chapter's still, made when someone asks for it (getPicture).
        if has_video {
            for (n, chapter) in chapters.iter_mut().enumerate() {
                chapter.picture = Some(format!("{item}-chapter-{n}"));
            }
        }
        Ok(chapters)
    }

    /// What subtitles a title has beyond its video's own tracks, as far as this person may see them.
    async fn title_subtitles(
        &self,
        viewer: &wms_core::Viewer,
        item: i64,
        info: &mut MediaInfo,
        media: &Path,
        inside: Vec<lib::InfoSubtitle>,
    ) -> Result<TitleSubtitles, Problem> {
        // For who may not see where it was recorded, a subtitle track or file that says it isn't there.
        let may_see = viewer.limits.can(wms_core::Feature::SeePlaces);
        let held = super::places::place_in(may_see, media).await?;
        let real = super::places::without_place_subtitles(info, &held);
        // Subtitle tracks: the file's own, then the files beside it.
        let mut sides = beside(self.library.side_files(viewer, item, "subtitle").await.map_err(library_problem)?);
        // Then the ones kept in the title's own `.wittyinfo`, which whoever may play the title may read.
        let (own, scratch) = written_out(inside).await;
        sides.extend(own);
        if !may_see {
            let looked = tokio::task::spawn_blocking(move || {
                sides.retain(|b| super::places::says_no_place(&b.path));
                sides
            });
            sides = looked.await.map_err(|e| Problem::internal(&e))?;
        }
        Ok(TitleSubtitles { sides, scratch, real, held })
    }

    /// A title this person may play, its first file, what that file holds, and what the title's own file says.
    async fn title_looked_at(
        &self,
        caller: &Caller,
        item_id: &str,
    ) -> Result<(lib::Item, Vec<lib::MediaFile>, lib::InfoPlayback), Problem> {
        let viewer = caller.viewer()?;
        let item = self.library.item(viewer, number(item_id)?).await.map_err(library_problem)?;
        use lib::ItemKind::{Episode, Extra, Movie, Track, Video};
        if !matches!(item.kind, Track | Movie | Episode | Video | Extra) {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "That can't be played")
                .detail("Only songs, films, episodes and videos play."));
        }
        self.check_player(viewer, item.id).await?;
        let files = self.library.media_files(viewer, item.id).await.map_err(library_problem)?;
        let reads = caller.reads(&self.core);
        let info = self.library.wittyinfo_playback_in(item.id, &reads).await.map_err(library_problem)?;
        Ok((item, files, info))
    }

    /// Starts an episode that plays from its maker's site.
    async fn start_far(
        &self,
        caller: &Caller,
        item: &lib::Item,
        sound: crate::podcasts::FarSound,
        info: wms_media::MediaInfo,
        position_ms: Option<i64>,
    ) -> Outcome<Playback> {
        let viewer = caller.viewer()?;
        let saved = self.library.progress(viewer, item.id).await.map_err(library_problem)?;
        // Counted, and refused when the account's time is up.
        let playing = self.core.start_playing(viewer).await.map_err(problem)?;
        let (id, mime) = (new_id()?, sound.mime);
        let audio: Vec<Track> = info.audio().enumerate().map(|(n, s)| track(n, s, None)).take(1).collect();
        // Shown to administrators by its name alone: where it comes from can be a password.
        let entry = Entry::new(
            viewer.account.id,
            viewer.session,
            How::Far(sound),
            std::path::PathBuf::from(&item.title),
            playing,
        );
        self.playbacks.insert(id.clone(), entry.item(item.id));
        Ok(Playback {
            id: id.clone(),
            kind: PlaybackKind::Music,
            has_video: false,
            method: PlaybackMethod::Direct,
            route: None,
            next: None,
            segments: Vec::new(),
            stereo3d: None,
            filters: None,
            aspect_ratio: None,
            volume_milli_db: None,
            reasons: Vec::new(),
            url: witty_client_api::Secret::new(address(&id, "file")),
            mime_type: mime.to_owned(),
            position_ms: position_ms.unwrap_or_else(|| lib::resume_at(saved, item.runtime_ms)),
            runtime_ms: item.runtime_ms,
            audio_track: audio.first().map(|_| 0),
            subtitle_track: None,
            audio_tracks: audio,
            subtitle_tracks: Vec::new(),
            chapters: Vec::new(),
            max_speed_percent: None,
            source: None,
            version: None,
            ladder: None,
        }
        .into())
    }

    async fn start_one(
        &self,
        caller: Caller,
        item_id: String,
        body: PlaybackRequest,
        start_at_ms: Option<i64>,
        (prefs, inside): (FilePrefs, Vec<lib::InfoSubtitle>),
    ) -> Outcome<Playback> {
        let viewer = caller.viewer()?;
        let item = self.library.item(viewer, number(&item_id)?).await.map_err(library_problem)?;
        let (kind, audio_only) = match item.kind {
            lib::ItemKind::Track => (PlaybackKind::Music, true),
            lib::ItemKind::Movie => (PlaybackKind::Film, false),
            lib::ItemKind::Episode => (PlaybackKind::Episode, false),
            lib::ItemKind::Video | lib::ItemKind::Extra => (PlaybackKind::Clip, false),
            _ => {
                return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "That can't be played")
                    .detail("Only songs, movies, episodes and videos play."));
            }
        };
        self.check_player(viewer, item.id).await?;
        // Only so many episodes a day, where the profile's rules say so. One refused for the time doesn't count.
        if item.kind == lib::ItemKind::Episode {
            self.core.may_play_for(viewer.account.id, &viewer.limits).await.map_err(problem)?;
            self.core.start_episode(viewer.account.id, &viewer.limits, item.id).await.map_err(problem)?;
        }
        // A title a module plays, such as a disc with its menus, is not played by the server: the app is sent to the module.
        if let Some(route) = self.library.item_modules(item.id).await.map_err(library_problem)?.play_route {
            // The module plays it, so nothing is counted here; a person whose time is up is told now, as for a file.
            self.core.may_play_for(viewer.account.id, &viewer.limits).await.map_err(problem)?;
            let saved = self.library.progress(viewer, item.id).await.map_err(library_problem)?;
            let mut route = route;
            let mut position = body.position_ms.unwrap_or_else(|| lib::resume_at(saved, item.runtime_ms));
            // A series disc goes on with its own episode, wherever it was last played, unless a place was asked for.
            if body.position_ms.is_none() && item.kind.playable() {
                let titles = self.library.disc_titles(viewer, item.id).await.map_err(library_problem)?;
                if let Some(next) = lib::next_title(&titles) {
                    route = lib::title_route(&route, next.title, next.position_ms);
                    position = next.position_ms;
                }
            }
            return Ok(Playback {
                version: None,
                id: new_id()?,
                kind,
                has_video: !audio_only,
                method: PlaybackMethod::Direct,
                route: Some(route),
                next: None,
                segments: Vec::new(),
                stereo3d: None,
                filters: None,
                aspect_ratio: None,
                volume_milli_db: None,
                reasons: Vec::new(),
                url: witty_client_api::Secret::new(String::new()),
                mime_type: String::new(),
                position_ms: position,
                runtime_ms: item.runtime_ms,
                audio_track: None,
                subtitle_track: None,
                audio_tracks: Vec::new(),
                subtitle_tracks: Vec::new(),
                chapters: Vec::new(),
                max_speed_percent: None,
                source: None,
                ladder: None,
            }
            .into());
        }
        let mut files = self.library.media_files(viewer, item.id).await.map_err(library_problem)?;
        if audio_only && let Some(source) = self.far_episode(item.id, &files).await? {
            // As its maker's site has it, when the device plays that. Otherwise it is fetched, and converted from here.
            if let Some(sound) = App::far_sound(&source)
                && let Some(info) = sound.facts()
                && self.goes_as_it_is(Some(&info), &body)?
            {
                return self.start_far(&caller, &item, sound, info, body.position_ms).await;
            }
            // Refused before anything is fetched when the account's time is up.
            self.core.may_play_for(viewer.account.id, &viewer.limits).await.map_err(problem)?;
            self.bring_episode(source).await?;
            files = self.library.media_files(viewer, item.id).await.map_err(library_problem)?;
        }
        let file = files.first().ok_or_else(Problem::not_found)?;
        let saved = self.library.progress(viewer, item.id).await.map_err(library_problem)?;
        // Counted, and refused when the account's time is up.
        let playing = self.core.start_playing(viewer).await.map_err(problem)?;
        let id = new_id()?;
        let runtime = item.runtime_ms;

        if audio_only {
            let mime = sound_type(&file.path);
            let info = match self.info_of(file).await {
                Ok(info) => Some(info),
                // Nobody knows what is in it, and its name says nothing a player goes by.
                Err(e) if mime == UNKNOWN_SOUND && !crate::midi::is_made(&file.path) => return Err(e),
                Err(_) => None,
            };
            // A MIDI song or a tune is played into a WAV file first. Any other goes out as it is only to a device
            // that says it plays that; for the rest its sound is converted, as a film's is.
            let midi = crate::midi::is_made(&file.path);
            if midi || self.goes_as_it_is(info.as_ref(), &body)? {
                let may_see = viewer.limits.can(wms_core::Feature::SeePlaces);
                let (file_sent, mime) =
                    if midi { (self.midi_wav(&file.path).await?, "audio/wav") } else { (file.path.clone(), mime) };
                // Known before the player is told what it will get.
                let (sent, mime, _) = self.plays_for(may_see, file_sent, mime).await?;
                let audio: Vec<Track> =
                    info.iter().flat_map(|i| i.audio().enumerate().map(|(n, s)| track(n, s, None))).take(1).collect();
                let how = How::Direct { path: sent, mime, no_places: !may_see };
                let entry =
                    Entry::new(viewer.account.id, viewer.session, how, file.path.clone(), playing).item(item.id);
                self.playbacks.insert(id.clone(), entry);
                return Ok(Playback {
                    version: None,
                    id: id.clone(),
                    kind,
                    has_video: false,
                    method: PlaybackMethod::Direct,
                    route: None,
                    next: None,
                    segments: Vec::new(),
                    stereo3d: None,
                    filters: None,
                    aspect_ratio: None,
                    volume_milli_db: None,
                    reasons: Vec::new(),
                    url: witty_client_api::Secret::new(address(&id, "file")),
                    mime_type: mime.to_owned(),
                    position_ms: body.position_ms.unwrap_or_else(|| lib::resume_at(saved, runtime)),
                    runtime_ms: runtime.or(info.as_ref().and_then(|i| i.duration_ms)),
                    audio_track: audio.first().map(|_| 0),
                    subtitle_track: None,
                    audio_tracks: audio,
                    subtitle_tracks: Vec::new(),
                    chapters: chapters(info.as_ref()),
                    max_speed_percent: None,
                    source: Some(source(file, info.as_ref())),
                    ladder: None,
                }
                .into());
            }
        }

        let settings = self.core.settings().await.map_err(problem)?;
        let theirs = self.core.my_stream_limits(viewer).await.map_err(problem)?;
        let rules = PlayRules::of(&settings).held_to(theirs);
        // What the player's menu says, or else what this person chose for home or for away.
        let choice = self.streaming_choice(&caller, body.quality.as_deref()).await?;
        if file.path.is_dir() {
            let asked = plan::Limits { max_height: choice.max_height, max_kbps: choice.max_kbps };
            let disc = rules.for_disc(!caller.origin.home, asked);
            let start = body.position_ms.unwrap_or_else(|| lib::resume_at(saved, runtime));
            return self
                .start_disc(
                    viewer.account.id,
                    viewer.session,
                    &file.path,
                    &item.title,
                    runtime,
                    start,
                    kind,
                    playing,
                    id,
                    disc,
                )
                .await;
        }
        // A Flash movie goes as it is, to the web app's own player: FFmpeg reads and converts none. Everything that
        // lets or refuses a title to play has been asked by now, the same as for any film.
        if wms_scan::names::kinds::is_flash(&file.path.to_string_lossy()) {
            let no_places = !viewer.limits.can(wms_core::Feature::SeePlaces);
            let how = How::Direct { path: file.path.clone(), mime: FLASH_TYPE, no_places };
            let entry = Entry::new(viewer.account.id, viewer.session, how, file.path.clone(), playing).item(item.id);
            self.playbacks.insert(id.clone(), entry);
            return Ok(Playback {
                version: None,
                id: id.clone(),
                kind,
                has_video: true,
                method: PlaybackMethod::Direct,
                route: None,
                next: None,
                segments: Vec::new(),
                stereo3d: None,
                filters: None,
                aspect_ratio: None,
                volume_milli_db: None,
                reasons: Vec::new(),
                url: witty_client_api::Secret::new(address(&id, "file")),
                mime_type: FLASH_TYPE.to_owned(),
                position_ms: 0,
                runtime_ms: None,
                audio_track: None,
                subtitle_track: None,
                audio_tracks: Vec::new(),
                subtitle_tracks: Vec::new(),
                chapters: Vec::new(),
                max_speed_percent: None,
                source: Some(source(file, None)),
                ladder: None,
            }
            .into());
        }
        let mut info = self.info_of(file).await?;
        if audio_only {
            // A song's cover or clip isn't asked for here.
            info.streams.retain(|s| s.kind != wms_media::StreamKind::Video);
        }
        let TitleSubtitles { sides, scratch, real, held } =
            self.title_subtitles(viewer, item.id, &mut info, &file.path, inside).await?;
        let device = device_of(&body)?;
        // The sizes it could be converted to; left out when there are none.
        let offered = self.engine().ok().map(|_| rungs(&rules, !caller.origin.home, &info)).filter(|r| !r.is_empty());
        let embedded: Vec<&StreamInfo> = info.subtitles().collect();
        let mut wished = body.subtitle_track;
        // The disc menus' language is the last word on sound and subtitles, once the owner has chosen one.
        let mut chosen = self.core.stored(vec!["menuLanguage".to_owned()]).await.map_err(problem)?;
        let menu = chosen.remove("menuLanguage").unwrap_or_default();
        let prefs = prefs.or_the_servers(&settings.playback, &body).or_the_menus(menu, &body);
        let (wish, mut sidecar_chosen) = subtitle_wish(wished, embedded.len());
        let mut request = PlanRequest {
            // The first time, where the title's file says to start (past a studio logo).
            position_ms: body
                .position_ms
                .or(start_at_ms.filter(|_| saved.is_none()))
                .or_else(|| audio_only.then(|| lib::resume_at(saved, runtime)))
                .map(|p| p.max(0) as u64),
            saved: saved.map(|p| SavedProgress {
                position_ms: p.position_ms.max(0) as u64,
                duration_ms: runtime.unwrap_or(0).max(0) as u64,
                watched: p.watched,
            }),
            resume_kind: ResumeKind::Video,
            max_bitrate_kbps: body.max_bitrate_kbps.and_then(|k| u32::try_from(k).ok()),
            audio_track: body.audio_track.and_then(|n| u32::try_from(n).ok()),
            subtitle: wish,
            // What the title's own file prefers counts only where the viewer didn't say.
            audio_language: body
                .audio_language
                .clone()
                .filter(|l| !l.is_empty())
                .or_else(|| body.audio_track.is_none().then(|| prefs.audio_language.clone()).filter(|l| !l.is_empty()))
                .unwrap_or_default(),
            subtitle_language: body
                .subtitle_language
                .clone()
                .filter(|l| !l.is_empty())
                .or_else(|| Some(prefs.subtitle_language.clone()).filter(|l| !l.is_empty()))
                .unwrap_or_default(),
            remote: !caller.origin.home,
            force_transcode: body.force_transcode.unwrap_or(false),
            burn_subtitle: body.burn_subtitles.unwrap_or(false),
            video_track: body.video_track.and_then(|n| u32::try_from(n).ok()).unwrap_or(0),
            file_parts: u32::try_from(files.len()).unwrap_or(1),
            measured_kbps: body.measured_kbps.and_then(|k| u32::try_from(k).ok()),
            device_stream_mode: body.streaming.and_then(|m| match m {
                StreamingMode::Standard => Some(StreamMode::Standard),
                StreamingMode::Robust => Some(StreamMode::Robust),
                _ => None,
            }),
            choice,
            limits: rules.limits,
            remote_limits: rules.remote_limits,
            // A file that can't be handed over is played as a remux: picture and sound alone.
            allow_direct: (audio_only || rules.allow_direct) && !matches!(held, wms_media::places::Found::Withheld(_)),
            server_stream_mode: Some(rules.stream_mode),
            // Songs are listened to for their sound: more than a film's, where the owner set nothing.
            audio_kbps: if audio_only && rules.audio_kbps == 0 { SONG_KBPS } else { rules.audio_kbps },
            song: audio_only,
            flatten_3d: body.flatten3d.unwrap_or(false),
            keep_styling: body.keep_styling.unwrap_or(false),
        };
        let mut chosen = plan::plan(&info, &device, &request);
        // The title's own file may say when to show subtitles, for a viewer who didn't pick a track (LIB2-033 neighbours: Go's subtitleByMode).
        if wished.is_none() && !(prefs.subtitle_mode.is_empty() && prefs.foreign_subtitles.is_empty()) {
            let audio_language = chosen
                .audio_track
                .and_then(|t| info.audio().nth(t.ordinal as usize))
                .and_then(|s| s.language.clone())
                .unwrap_or_default();
            let all: Vec<(String, bool)> = embedded
                .iter()
                .map(|s| (s.language.clone().unwrap_or_default(), s.forced))
                .chain(sides.iter().map(|b| (b.language.clone().unwrap_or_default(), b.forced)))
                .collect();
            let now = chosen.subtitle_track.map(|t| t.ordinal as i32).unwrap_or(-1);
            let by_mode = subtitle_by_mode(&prefs, &all, &audio_language, now);
            if by_mode != now {
                wished = Some(by_mode);
                let (wish, sidecar) = subtitle_wish(wished, embedded.len());
                (request.subtitle, sidecar_chosen) = (wish, sidecar);
                chosen = plan::plan(&info, &device, &request);
            }
        }

        self.warm_subtitles(sides.iter().map(|b| b.path.clone()).collect());
        let (subtitles, subtitle_tracks) =
            subtitle_list(&embedded, &sides, &real, |n| address(&id, &format!("subtitles/{n}.vtt")));
        let audio_tracks: Vec<Track> = info.audio().enumerate().map(|(n, s)| track(n, s, None)).collect();
        let subtitle_chosen = sidecar_chosen
            .filter(|n| *n < subtitles.len())
            .or_else(|| chosen.subtitle_track.map(|t| t.ordinal as usize));

        let method = match chosen.method {
            Method::Direct => PlaybackMethod::Direct,
            Method::Remux => PlaybackMethod::Remux,
            Method::Transcode => PlaybackMethod::Transcode,
        };
        let reasons: Vec<PlaybackReason> = chosen
            .reasons
            .iter()
            .map(|r| PlaybackReason { code: r.code.as_str().to_owned(), detail: r.detail.clone() })
            .collect();
        let has_video = chosen.video.is_some();
        // A film stored in several files is one stream as long as all of them.
        let duration_ms = if files.len() > 1 {
            let mut total = Some(0);
            for part in &files {
                total = total.zip(self.info_of(part).await?.duration_ms).map(|(sum, ms)| sum + ms);
            }
            total.or(runtime)
        } else {
            runtime.or(info.duration_ms)
        }
        .unwrap_or(0);
        // A file that doesn't say how long it is is read through for it, before it is converted.
        let duration_ms = match duration_ms {
            0 if chosen.method != Method::Direct => {
                let engine = self.engine()?;
                engine.tools.with_length(&file.path, info.clone()).await.duration_ms.unwrap_or(0)
            }
            known => known,
        };

        let (how, url, mime) = if chosen.method == Method::Direct {
            let mime = if audio_only { sound_type(&file.path) } else { video_type(&file.path) };
            let no_places = !viewer.limits.can(wms_core::Feature::SeePlaces);
            (How::Direct { path: file.path.clone(), mime, no_places }, address(&id, "file"), mime)
        } else {
            let engine = self.engine()?;
            if wms_media::unreadable::has_nothing_to_decode(&info) {
                return Err(unreadable(&file.path, "", Some(&info)));
            }
            if duration_ms <= 0 {
                return Err(unreadable(&file.path, "no length", Some(&info)));
            }
            let (input, list) = self.stream_input(engine, &id, &files, &info).await?;
            let hdr = if info.video().and_then(|v| v.video.as_ref()).and_then(|v| v.color_transfer.as_deref())
                == Some("arib-std-b67")
            {
                HdrRange::Hlg
            } else {
                HdrRange::Pq
            };
            let mut spec = Spec::from_plan(&id, input, duration_ms as f64 / 1000.0, &chosen, hdr);
            rules.apply(&mut spec);
            engine.selector.set_paths_off(&settings.playback.gpu_paths_off);
            spec.quality.hw = allowed_hardware(&settings.hw_encoders, &engine.hardware);
            spec.item_id = item.id;
            if let Some(v) = info.video() {
                spec.video_codec = v.codec.clone();
                if let Some(f) = &v.video {
                    spec.sized_as(f);
                }
            }
            if !spec.copy_video {
                let facts = info.video().and_then(|v| v.video.as_ref());
                spec.video_filter = facts.and_then(|f| picture_filter(f, request.flatten_3d));
            }
            // A small machine converts a 4K picture to 720 lines (LIB2-051).
            let capped = engine.sessions.cap_for_machine(&mut spec);
            if chosen.burns_subtitles() {
                if let Some(t) = chosen.subtitle_track {
                    let text = embedded.get(t.ordinal as usize).is_some_and(|s| is_text_subtitle(&s.codec));
                    let index = real.get(t.ordinal as usize).copied().unwrap_or(t.ordinal);
                    spec = spec.with_burn(Burn { index, text, file: None });
                }
            } else if body.burn_subtitles == Some(true)
                && let Some(b) = sidecar_chosen.and_then(|n| sides.get(n - embedded.len()))
            {
                spec = spec.with_burn(Burn { index: 0, text: true, file: Some(b.path.clone()) });
            }
            let mut renditions = Vec::new();
            // The plan only knows the file's own tracks: a track from a file beside it is listed when the device reads them there.
            let beside_listed = sidecar_chosen.is_some()
                && body.burn_subtitles != Some(true)
                && device.hls
                && device.subtitles.iter().any(|e| e.hls == Some(true));
            if chosen.subtitle.delivery == SubtitleDelivery::Hls || beside_listed {
                for (n, sub) in subtitles.iter().enumerate().filter(|(_, s)| s.text) {
                    let t = &subtitle_tracks[n];
                    renditions.push((
                        n,
                        Rendition {
                            stream: match sub.source {
                                Source::Stream(i) => i,
                                Source::File(_) => 0,
                            },
                            file: match &sub.source {
                                Source::File(p) => Some(p.clone()),
                                Source::Stream(_) => None,
                            },
                            format: "webvtt".into(),
                            name: t.title.clone().or_else(|| t.language.clone()).unwrap_or_else(|| "Subtitles".into()),
                            language: t.language.clone().unwrap_or_default(),
                            default: subtitle_chosen == Some(n),
                            forced: t.forced,
                        },
                    ));
                }
            }
            let shown: Vec<Rendition> = renditions.iter().map(|(_, r)| r.clone()).collect();
            let (src_w, src_h) = info.video().and_then(|v| v.video.as_ref()).map_or((0, 0), |f| (f.width, f.height));
            let width_for = |h: u32| {
                if src_w > 0 && src_h > 0 {
                    (u64::from(h) * u64::from(src_w) / u64::from(src_h) / 2 * 2) as u32
                } else {
                    0
                }
            };
            // A robust stream is a ladder: one conversion for each step, which the master playlist lists. A weak computer
            // makes one alone.
            let ladder =
                chosen.stream.ladder.as_ref().filter(|l| l.rungs.len() > 1 && !spec.growing && !rules.low_power);
            // The playback's id is its address: what the stream logs goes under the title instead.
            spec.log_session = Some(format!("item-{}", item.id));
            let mut specs: Vec<Spec> = Vec::new();
            let mut start = 0;
            if let Some(l) = ladder {
                start = l.start;
                for (k, r) in l.rungs.iter().enumerate() {
                    let mut step = spec.clone();
                    step.id = format!("{id}-{k}");
                    step.group = Some(id.clone());
                    step.max_height = Some(match spec.max_height {
                        Some(most) if capped => r.height.min(most),
                        _ => r.height,
                    });
                    step.video_bitrate = Some(rules.video_rate(r.kbps.saturating_sub(LADDER_AUDIO_KBPS).max(100)));
                    // The sound keeps to the share left for it.
                    let sound = step.quality.audio_rate.as_deref().map_or(0, wms_media::hw::parse_rate);
                    if sound == 0 || sound > i64::from(LADDER_AUDIO_KBPS) * 1000 {
                        step.quality.audio_rate = Some(format!("{LADDER_AUDIO_KBPS}k"));
                    }
                    step.quality.capped = true;
                    let height = step.max_height.unwrap_or(r.height);
                    let height = if src_h > 0 { height.min(src_h) } else { height };
                    let (codecs, range) = variant_names(&info, &chosen, height);
                    step.variant = Some(Variant {
                        codecs,
                        range,
                        bandwidth_kbps: r.kbps,
                        width: width_for(height),
                        height,
                        subtitles: shown.clone(),
                    });
                    specs.push(step);
                }
            } else {
                let height = spec.out_height();
                let (codecs, range) = variant_names(&info, &chosen, height);
                spec.variant = Some(Variant {
                    codecs,
                    range,
                    bandwidth_kbps: chosen.max_total_kbps.unwrap_or(0),
                    width: width_for(height),
                    height,
                    subtitles: shown,
                });
                specs.push(spec);
            }
            let ids: Vec<String> = specs.iter().map(|s| s.id.clone()).collect();
            let makes = specs.first().map_or("Picture and sound", crate::play_tasks::makes);
            // A stream that grows as the file is read is left alone when another is started.
            // So is a song: the next one, which may be the same again, is made ready while this one plays.
            let replaceable = !audio_only && !specs.iter().any(|s| s.growing);
            for (k, step) in specs.into_iter().enumerate() {
                match engine.sessions.ensure(step).await {
                    // The step played first is made from where it will be played, before the player asks.
                    Ok(made) if k == start => made.warm_at(chosen.position_ms as f64 / 1000.0).await,
                    Ok(_) => {}
                    Err(e) => {
                        for made in &ids {
                            engine.sessions.stop(made).await;
                        }
                        return Err(hls_problem(e));
                    }
                }
            }
            let stopper: Stopper = {
                let (engine, ids) = (engine.clone(), ids.clone());
                Arc::new(move || {
                    let (engine, ids) = (engine.clone(), ids.clone());
                    Box::pin(async move {
                        for made in &ids {
                            engine.sessions.stop(made).await;
                        }
                    })
                })
            };
            let entry = Entry::new(viewer.account.id, viewer.session, How::Hls, file.path.clone(), playing)
                .item(item.id)
                .subtitles(subtitles, renditions.iter().map(|(n, _)| *n).collect())
                .rungs(ids, start)
                .replaceable(replaceable)
                .list(list)
                .scratch(scratch)
                .stopping(stopper);
            // What only goes into another container is no conversion to speak of.
            if chosen.method == Method::Transcode {
                self.list_conversion(&id, &entry, &item.title, makes);
            }
            self.playbacks.insert(id.clone(), entry);
            return Ok(Playback {
                version: None,
                id: id.clone(),
                kind,
                has_video,
                method,
                route: None,
                next: None,
                segments: Vec::new(),
                stereo3d: stereo(Some(&info)),
                filters: None,
                aspect_ratio: None,
                volume_milli_db: None,
                reasons,
                url: witty_client_api::Secret::new(address(&id, "master.m3u8")),
                mime_type: HLS_TYPE.to_owned(),
                position_ms: chosen.position_ms as i64,
                runtime_ms: Some(duration_ms),
                audio_track: chosen.audio_track.map(|t| t.ordinal as i32),
                subtitle_track: subtitle_chosen.map(|n| n as i32),
                audio_tracks,
                subtitle_tracks,
                chapters: chapters(Some(&info)),
                max_speed_percent: None,
                source: Some(source(file, Some(&info))),
                ladder: offered.clone(),
            }
            .into());
        };
        let entry = Entry::new(viewer.account.id, viewer.session, how, file.path.clone(), playing)
            .item(item.id)
            .scratch(scratch)
            .subtitles(subtitles, Vec::new());
        self.playbacks.insert(id.clone(), entry);
        Ok(Playback {
            version: None,
            id,
            kind,
            has_video,
            method,
            route: None,
            next: None,
            segments: Vec::new(),
            stereo3d: stereo(Some(&info)),
            filters: None,
            aspect_ratio: None,
            volume_milli_db: None,
            reasons,
            url: witty_client_api::Secret::new(url),
            mime_type: mime.to_owned(),
            position_ms: chosen.position_ms as i64,
            runtime_ms: Some(duration_ms),
            audio_track: chosen.audio_track.map(|t| t.ordinal as i32),
            subtitle_track: subtitle_chosen.map(|n| n as i32),
            audio_tracks,
            subtitle_tracks,
            chapters: chapters(Some(&info)),
            max_speed_percent: None,
            source: Some(source(file, Some(&info))),
            ladder: offered.clone(),
        }
        .into())
    }
}

/// The subtitles of a title beyond the video's own tracks, and where the video's own lie in it.
struct TitleSubtitles {
    sides: Vec<Beside>,
    /// Where those from a `.wittyinfo` were written out, for as long as they are read.
    scratch: Option<tempfile::TempDir>,
    /// Where each track that stays is in the file.
    real: Vec<u32>,
    held: wms_media::places::Found,
}

/// Every subtitle track as a player counts them, the video's own first: what each is read from, and what is said of
/// it. `url_of` is where the text of the nth is.
fn subtitle_list(
    embedded: &[&StreamInfo],
    sides: &[Beside],
    real: &[u32],
    url_of: impl Fn(usize) -> String,
) -> (Vec<Subtitle>, Vec<Track>) {
    let mut subtitles: Vec<Subtitle> = embedded
        .iter()
        .enumerate()
        .map(|(n, s)| Subtitle { source: Source::Stream(real[n]), text: is_text_subtitle(&s.codec) })
        .collect();
    subtitles.extend(sides.iter().map(|b| Subtitle { source: Source::File(b.path.clone()), text: true }));
    let mut tracks: Vec<Track> =
        embedded.iter().enumerate().map(|(n, s)| track(n, s, subtitles[n].text.then(|| url_of(n)))).collect();
    for (k, b) in sides.iter().enumerate() {
        let n = embedded.len() + k;
        let title = b.title.clone().or_else(|| b.path.file_name().map(|f| f.to_string_lossy().into_owned()));
        let title = title.filter(|t| !t.is_empty());
        tracks.push(Track {
            sdh: b.sdh || title.as_deref().is_some_and(says_sdh),
            commentary: b.commentary || title.as_deref().is_some_and(says_commentary),
            index: i32::try_from(n).unwrap_or(i32::MAX),
            codec: b.path.extension().and_then(|e| e.to_str()).unwrap_or("subrip").to_ascii_lowercase(),
            language: b.language.clone(),
            title,
            channels: None,
            default: b.default,
            forced: b.forced,
            url: Some(witty_client_api::Secret::new(url_of(n))),
        });
    }
    (subtitles, tracks)
}

/// What the device says it can play, held to a sane range (LIB2-013).
fn device_of(body: &PlaybackRequest) -> Result<plan::PlaybackDevice, Problem> {
    let device: Option<plan::PlaybackDevice> = same(&body.device);
    let bad = || Problem::new(StatusCode::BAD_REQUEST, "invalid", "The device can't be read").field("/device");
    device.map(|d| d.cleaned()).ok_or_else(bad)
}

/// The rate of a converted song, where the owner set none.
const SONG_KBPS: u32 = 256;

/// The conversions this viewer could ask for of this file.
fn rungs(rules: &PlayRules, away: bool, info: &wms_media::MediaInfo) -> Vec<PlaybackRung> {
    let Some(v) = info.video().and_then(|s| s.video.as_ref()) else { return Vec::new() };
    let kbps = info.bitrate.and_then(|b| u32::try_from(b / 1000).ok()).unwrap_or(0);
    let int = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
    rules
        .ladder(away, v.width, v.height, kbps)
        .into_iter()
        .map(|(height, kbps)| PlaybackRung { height: int(height), bitrate_kbps: int(kbps) })
        .collect()
}

/// Facts about the file being played, for a player's details panel. A file that couldn't be read says only its size.
fn source(file: &lib::MediaFile, info: Option<&wms_media::MediaInfo>) -> PlaybackSource {
    let of = |n: i64| (n > 0).then_some(n);
    let codecs = |kind| -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for s in info.iter().flat_map(|i| &i.streams).filter(|s| s.kind == kind) {
            if !s.codec.is_empty() && !all.contains(&s.codec) {
                all.push(s.codec.clone());
            }
        }
        all
    };
    let is_picture =
        |s: &&StreamInfo| s.kind == wms_media::StreamKind::Video && s.video.as_ref().is_none_or(|v| !v.still);
    let video = info.and_then(|i| i.streams.iter().find(is_picture));
    let facts = video.and_then(|s| s.video.as_ref());
    let side = |n: u32| i32::try_from(n).ok().filter(|n| *n > 0);
    PlaybackSource {
        container: info.map(|i| i.container.clone()).filter(|c| !c.is_empty()),
        size_bytes: of(file.size),
        bitrate_kbps: info.and_then(|i| i.bitrate).and_then(of).map(|b| (b + 500) / 1000),
        video_codec: video.map(|s| s.codec.clone()).filter(|c| !c.is_empty()),
        width: facts.and_then(|v| side(v.width)),
        height: facts.and_then(|v| side(v.height)),
        audio_codecs: codecs(wms_media::StreamKind::Audio),
        subtitle_codecs: codecs(wms_media::StreamKind::Subtitle),
    }
}

/// What a title's own `.wittyinfo` prefers about the tracks, where the viewer didn't pick.
#[derive(Debug, Clone, Default)]
struct FilePrefs {
    audio_language: String,
    subtitle_language: String,
    /// off, forced or always.
    subtitle_mode: String,
    /// The language of subtitles for sound in another one: the server's own choice, where nobody has a wish.
    foreign_subtitles: String,
}

impl FilePrefs {
    /// These, and the server's own languages where neither the title nor the viewer has a wish.
    fn or_the_servers(mut self, server: &wms_core::PlaybackSettings, body: &PlaybackRequest) -> Self {
        let said = |l: &Option<String>| l.as_ref().is_some_and(|l| !l.is_empty());
        if self.audio_language.is_empty() && !said(&body.audio_language) {
            self.audio_language.clone_from(&server.audio_language);
        }
        if self.subtitle_language.is_empty() && self.subtitle_mode.is_empty() && !said(&body.subtitle_language) {
            self.foreign_subtitles.clone_from(&server.subtitle_language);
        }
        self
    }

    /// Where neither the viewer nor the server's playback settings named a language, the menu language is used.
    fn or_the_menus(mut self, menu: String, body: &PlaybackRequest) -> Self {
        let said = |l: &Option<String>| l.as_ref().is_some_and(|l| !l.is_empty());
        if self.audio_language.is_empty() && !said(&body.audio_language) {
            self.audio_language.clone_from(&menu);
        }
        if self.subtitle_language.is_empty()
            && self.foreign_subtitles.is_empty()
            && self.subtitle_mode.is_empty()
            && !said(&body.subtitle_language)
        {
            self.foreign_subtitles = menu;
        }
        self
    }

    fn of(info: &wms_library::InfoPlayback) -> Self {
        Self {
            audio_language: info.audio_language.clone(),
            subtitle_language: info.subtitle_language.clone(),
            subtitle_mode: info.subtitle_mode.clone(),
            foreign_subtitles: String::new(),
        }
    }
}

/// What a viewer's subtitle track number asks for: the plan's wish, and a track beside the file when it is one.
fn subtitle_wish(wished: Option<i32>, embedded: usize) -> (SubtitleWish, Option<usize>) {
    let wish = match wished {
        Some(n) if n >= 0 && (n as usize) < embedded => SubtitleWish::Track(n as u32),
        Some(_) => SubtitleWish::Off,
        None => SubtitleWish::Auto,
    };
    (wish, wished.and_then(|n| usize::try_from(n).ok()).filter(|n| *n >= embedded))
}

/// The subtitle track a file's `subtitleMode` picks, or `now` (what was chosen) when it says nothing more. -1 is none.
/// `off` shows none; `forced` shows a forced track in the sound's language, else any forced one; `always` keeps the
/// chosen track, else the first in the preferred language, else the first.
fn subtitle_by_mode(prefs: &FilePrefs, tracks: &[(String, bool)], audio_language: &str, now: i32) -> i32 {
    let index = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    match prefs.subtitle_mode.as_str() {
        "off" => -1,
        "forced" => {
            let forced = || tracks.iter().enumerate().filter(|(_, (_, f))| *f);
            forced()
                .find(|(_, (l, _))| wms_play::plan::same_language(l, audio_language))
                .or_else(|| forced().next())
                .map_or(-1, |(n, _)| index(n))
        }
        "always" if now >= 0 => now,
        "always" => tracks
            .iter()
            .position(|(l, _)| {
                prefs.subtitle_language.is_empty() || wms_play::plan::same_language(l, &prefs.subtitle_language)
            })
            .or_else(|| (!tracks.is_empty()).then_some(0))
            .map_or(now, index),
        _ if now >= 0 || wms_play::plan::same_language(audio_language, &prefs.foreign_subtitles) => now,
        _ => tracks
            .iter()
            .position(|(l, forced)| !forced && wms_play::plan::same_language(l, &prefs.foreign_subtitles))
            .map_or(now, index),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_copied_picture_is_named_only_when_certain() {
        use wms_media::{StreamInfo, StreamKind};
        let named = |codec: &str, profile: &str, level| {
            let s: StreamInfo = serde_json::from_value(serde_json::json!({
                "index": 0, "kind": StreamKind::Video, "codec": codec, "codecTag": "", "profile": profile, "level": level,
                "default": false, "forced": false,
            }))
            .ok()?;
            super::copied_picture_name(&s)
        };
        assert_eq!(named("h264", "High", 41).as_deref(), Some("avc1.640029"));
        assert_eq!(named("h264", "Constrained Baseline", 30).as_deref(), Some("avc1.42401e"));
        assert_eq!(named("hevc", "Main 10", 150).as_deref(), Some("hvc1.2.4.L150.B0"));
        assert_eq!(named("h264", "High 10", 41), None);
        assert_eq!(named("vp9", "Profile 0", 40), None);
    }

    #[test]
    fn the_owners_setting_narrows_the_hardware_encoders() {
        let have: Vec<String> = ["h264_nvenc", "h264_qsv", "h264_vaapi"].map(String::from).to_vec();
        assert_eq!(super::allowed_hardware("auto", &have), have);
        assert_eq!(super::allowed_hardware("h264_vaapi, h264_nvenc", &have), ["h264_vaapi", "h264_nvenc"]);
        assert_eq!(super::allowed_hardware("h264_amf", &have), Vec::<String>::new());
        assert!(super::allowed_hardware("", &have).is_empty());
    }

    #[test]
    fn interlaced_and_3d_pictures_get_their_filters() {
        use wms_media::{Stereo3d, VideoFacts};
        let info =
            |interlaced, stereo| VideoFacts { width: 1920, height: 1080, interlaced, stereo, ..VideoFacts::default() };
        let bwdif = "bwdif=mode=send_frame:parity=auto:deint=interlaced";
        assert_eq!(super::picture_filter(&info(false, None), true), None);
        assert_eq!(super::picture_filter(&info(true, None), false).as_deref(), Some(bwdif));
        let both = super::picture_filter(&info(true, Some(Stereo3d::TopBottom)), true).unwrap_or_default();
        assert_eq!(both, format!("{bwdif},crop=iw:ih/2:0:0,scale=iw:ih*2,setsar=1"));
        assert_eq!(super::picture_filter(&info(false, Some(Stereo3d::TopBottom)), false), None, "only when asked");
    }

    use super::{FilePrefs, subtitle_by_mode};

    fn prefs(mode: &str, language: &str) -> FilePrefs {
        FilePrefs {
            audio_language: String::new(),
            subtitle_language: language.into(),
            subtitle_mode: mode.into(),
            ..FilePrefs::default()
        }
    }

    /// A file's own say about subtitles, for a viewer who picked none: off, forced in the sound's language, always.
    #[test]
    fn a_files_subtitle_mode_picks_the_track() {
        let tracks = [("fra".to_owned(), false), ("deu".to_owned(), true), ("eng".to_owned(), true)];
        assert_eq!(subtitle_by_mode(&prefs("off", ""), &tracks, "eng", 0), -1);
        // Forced: the sound's language first, else any forced track, else none.
        assert_eq!(subtitle_by_mode(&prefs("forced", ""), &tracks, "en", -1), 2);
        assert_eq!(subtitle_by_mode(&prefs("forced", ""), &tracks, "jpn", -1), 1);
        assert_eq!(subtitle_by_mode(&prefs("forced", ""), &tracks[..1], "eng", -1), -1);
        // Always: what was chosen stays; else the language asked for; else the first.
        assert_eq!(subtitle_by_mode(&prefs("always", "deu"), &tracks, "eng", 0), 0);
        assert_eq!(subtitle_by_mode(&prefs("always", "de"), &tracks, "eng", -1), 1);
        assert_eq!(subtitle_by_mode(&prefs("always", "jpn"), &tracks, "eng", -1), 0);
        assert_eq!(subtitle_by_mode(&prefs("always", ""), &[], "eng", -1), -1);
        // Nothing said: the plan's choice stands.
        assert_eq!(subtitle_by_mode(&prefs("", ""), &tracks, "eng", 1), 1);
    }
}
