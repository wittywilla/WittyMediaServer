// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Playing: how a title reaches a device. One call says what the device can play and gets the way to play; what comes
//! after is the playback's own addresses (the file, or the HLS pieces).

use std::{path::Path, sync::Arc, time::Duration};

use axum::{body::Body, response::Response};
use bytes::Bytes;
use http::{HeaderValue, header};
use wms_api::{Outcome, Problem, server::PlaybackApi};
use wms_library as lib;
use wms_media::{MediaInfo, StreamInfo};
use wms_play::{
    hls::{Burn, HdrRange, HlsError, Input, LadderEntry, Meaning, Rendition, Spec, Variant},
    plan::{self, Method, PlanRequest, ResumeKind, SavedProgress, StreamMode, SubtitleDelivery, SubtitleWish},
};

use super::{ranged, stream::sound_type, *};
use crate::{
    App, Caller,
    play::{DISC_SEGMENT_SEC, DiscRun, Engine, Entry, How, Source, Stopper, Subtitle, new_id},
};

const HLS_TYPE: &str = "application/vnd.apple.mpegurl";

/// Where a playback's addresses are.
fn address(id: &str, rest: &str) -> String {
    format!("{}/playbacks/{id}/{rest}", witty_client_api::BASE_PATH)
}

/// What a video file's name says it is.
fn video_type(path: &Path) -> &'static str {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("mp4" | "m4v") => "video/mp4",
        Some("mkv") => "video/x-matroska",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("avi") => "video/x-msvideo",
        Some("ts" | "m2ts" | "mts") => "video/mp2t",
        Some("mpg" | "mpeg") => "video/mpeg",
        _ => "application/octet-stream",
    }
}

fn is_text_subtitle(codec: &str) -> bool {
    matches!(codec, "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "mov_text" | "text")
}

fn track(index: usize, s: &StreamInfo, url: Option<String>) -> Track {
    Track {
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

/// An answer's headers for a playlist or a piece of one: never kept, since it is about one moment of one stream.
fn text_answer(kind: &'static str, body: impl Into<Body>) -> Response {
    let mut response = Response::new(body.into());
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// What the player is to do about a conversion that couldn't give a piece.
fn hls_problem(error: HlsError) -> Problem {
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
        Meaning::Failure => Problem::internal(&words),
    }
}

/// Asked too early: nothing has failed, ask again.
fn busy() -> Problem {
    Problem::new(StatusCode::SERVICE_UNAVAILABLE, "busy", "The server is still making this part")
        .retry_after(Duration::from_secs(2))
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
        .detail("FFmpeg wasn't found, or the server is still looking for it.")
}

fn pace(p: wms_play::hls::Pace) -> PlaybackPace {
    let percent = |x: f64| (x * 100.0).round().clamp(0.0, 1_000_000.0) as i32;
    PlaybackPace {
        speed_percent: percent(p.speed),
        rate_percent: percent(p.rate),
        lead_seconds: p.lead_sec.round().clamp(0.0, 1_000_000.0) as i32,
        keeping_up: p.keeping_up,
        fastest: p.fastest,
    }
}

/// The subtitle files beside a title: where, and what they are.
struct Beside {
    path: std::path::PathBuf,
    language: Option<String>,
    title: Option<String>,
    forced: bool,
    default: bool,
}

fn beside(files: Vec<lib::SideFile>) -> Vec<Beside> {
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
        })
        .collect()
}

/// A file or title the guard refused, or that can't be read.
fn protected(why: impl std::fmt::Display) -> Problem {
    Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "protected", "That file can't be played").detail(why.to_string())
}

/// The files that make up a disc's main title.
struct Title {
    listed: Vec<wms_play::disc::ListedFile>,
    /// `[file, offset, length]`, as the disc contract names a stream.
    extents: Vec<[i64; 3]>,
    container: &'static str,
    /// What the guard looks at: the folder or the image.
    guard: std::path::PathBuf,
    /// A file to read the title's tracks from.
    probe: Option<std::path::PathBuf>,
    dvd: bool,
}

/// `VTS_01_2.VOB` is part 2 of title set 01; the menu parts (0) are not the film.
fn vob_name(name: &str) -> Option<(String, u32)> {
    let stem = name.strip_suffix(".VOB")?;
    let mut parts = stem.split('_');
    let (vts, set, part) = (parts.next()?, parts.next()?, parts.next()?);
    let part = part.parse::<u32>().ok().filter(|p| *p >= 1)?;
    (vts == "VTS" && parts.next().is_none()).then(|| (set.to_owned(), part))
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

    fn engine(&self) -> Result<&Arc<Engine>, Problem> {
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
            () = entry.playing.ended() => Err(hls_problem(HlsError::NotAllowed)),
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
            () = entry.playing.ended() => Err(hls_problem(HlsError::NotAllowed)),
        }
    }

    /// Which files of a disc make its main title, and where in them it lies. The host doesn't read a disc's own tables (a
    /// disc module does, and says which title is the film), so it plays what is biggest: the largest title set of a
    /// DVD, the largest clip of a Blu-ray.
    async fn main_title(&self, path: &Path) -> Result<Title, Problem> {
        let unsupported = |why: &'static str| {
            Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "unsupported_disc", "That disc can't be played here")
                .detail(why)
        };
        let mut found: Option<Title> = None;
        if path.is_file() {
            // A DVD image: its title files are found in its ISO 9660 side. A Blu-ray image has only UDF.
            let image = path.to_path_buf();
            let files = tokio::task::spawn_blocking({
                let image = image.clone();
                move || crate::iso::video_ts(&image)
            })
            .await
            .ok()
            .flatten()
            .ok_or_else(|| unsupported("Only DVD images play so far; a Blu-ray image needs a disc module."))?;
            let mut sets: std::collections::BTreeMap<String, Vec<(u32, crate::iso::Found)>> = Default::default();
            for f in files {
                if let Some((set, part)) = vob_name(&f.name) {
                    sets.entry(set).or_default().push((part, f));
                }
            }
            let mut best = sets
                .into_values()
                .max_by_key(|f| f.iter().map(|x| x.1.size).sum::<u64>())
                .ok_or_else(|| unsupported("There is no title in that image."))?;
            best.sort_by_key(|f| f.0);
            let name = image.file_name().map_or_else(|| "disc".into(), |n| n.to_string_lossy().into_owned());
            found = Some(Title {
                listed: vec![wms_play::disc::ListedFile { name, path: image.clone() }],
                extents: best.iter().map(|(_, f)| [0, f.offset as i64, f.size as i64]).collect(),
                container: "mpeg",
                guard: image,
                probe: None,
                dvd: true,
            });
        } else {
            let upper = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_ascii_uppercase());
            let child = |name: &str| {
                let direct = upper(path).as_deref() == Some(name).then(|| path.to_path_buf());
                direct.or_else(|| {
                    std::fs::read_dir(path)
                        .ok()?
                        .flatten()
                        .map(|e| e.path())
                        .find(|p| upper(p).as_deref() == Some(name))
                })
            };
            if let Some(titles) = child("VIDEO_TS") {
                let mut dir =
                    tokio::fs::read_dir(&titles).await.map_err(|_| unsupported("That folder can't be read."))?;
                let mut sets: std::collections::BTreeMap<String, Vec<(u32, String, std::path::PathBuf, u64)>> =
                    Default::default();
                while let Ok(Some(e)) = dir.next_entry().await {
                    let name = e.file_name().to_string_lossy().to_ascii_uppercase();
                    if let (Some((set, part)), Ok(meta)) = (vob_name(&name), e.metadata().await) {
                        sets.entry(set).or_default().push((part, name, e.path(), meta.len()));
                    }
                }
                let mut best = sets
                    .into_values()
                    .max_by_key(|f| f.iter().map(|x| x.3).sum::<u64>())
                    .ok_or_else(|| unsupported("There is no title in that folder."))?;
                best.sort_by_key(|f| f.0);
                found = Some(Title {
                    extents: best.iter().enumerate().map(|(i, f)| [i as i64, 0, f.3 as i64]).collect(),
                    probe: best.first().map(|f| f.2.clone()),
                    listed: best
                        .iter()
                        .map(|f| wms_play::disc::ListedFile { name: f.1.clone(), path: f.2.clone() })
                        .collect(),
                    container: "mpeg",
                    guard: titles,
                    dvd: true,
                });
            } else if let Some(root) = child("BDMV").or_else(|| child("BDAV")) {
                let streams =
                    std::fs::read_dir(root.join("STREAM")).or_else(|_| std::fs::read_dir(root.join("stream")));
                let mut clips: Vec<(String, std::path::PathBuf, u64)> = streams
                    .map_err(|_| unsupported("That folder has no clips."))?
                    .flatten()
                    .filter(|e| {
                        let n = e.file_name().to_string_lossy().to_ascii_lowercase();
                        n.ends_with(".m2ts") || n.ends_with(".mts")
                    })
                    .filter_map(|e| {
                        Some((e.file_name().to_string_lossy().into_owned(), e.path(), e.metadata().ok()?.len()))
                    })
                    .collect();
                clips.sort_by_key(|c| std::cmp::Reverse(c.2));
                let (name, clip, size) =
                    clips.into_iter().next().ok_or_else(|| unsupported("That folder has no clips."))?;
                found = Some(Title {
                    extents: vec![[0, 0, size as i64]],
                    probe: Some(clip.clone()),
                    listed: vec![wms_play::disc::ListedFile { name, path: clip }],
                    container: "mpegts",
                    guard: path.to_path_buf(),
                    dvd: false,
                });
            }
        }
        let title = found.ok_or_else(|| unsupported("That isn't a DVD or Blu-ray folder or image."))?;
        wms_guard::check_disc(&title.guard).map_err(protected)?;
        Ok(title)
    }

    /// Starts a disc: the main title of a DVD or Blu-ray folder, or of a DVD image, converted as it plays.
    #[allow(clippy::too_many_arguments)]
    async fn start_disc(
        &self,
        account: i64,
        login: i64,
        path: &Path,
        runtime: Option<i64>,
        start_ms: i64,
        body: &PlaybackRequest,
        kind: PlaybackKind,
        playing: wms_core::Playing,
        id: String,
    ) -> Outcome<Playback> {
        let engine = self.engine()?;
        let title = self.main_title(path).await?;
        // What the title holds, as far as the first file says: its sound and subtitle tracks, and chapters when it has any.
        let info = match &title.probe {
            Some(p) => engine.tools.probe(p).await.ok(),
            None => None,
        };
        let mut seconds = 0.0;
        if let Some(p) = &title.probe
            && title.dvd
        {
            // Every file of a title set is part of it.
            for f in &title.listed {
                let ms = if &f.path == p || title.listed.len() > 1 {
                    engine.tools.probe(&f.path).await.ok().and_then(|i| i.duration_ms)
                } else {
                    None
                };
                seconds += ms.unwrap_or(0) as f64 / 1000.0;
            }
        } else if let Some(ms) = info.as_ref().and_then(|i| i.duration_ms) {
            seconds = ms as f64 / 1000.0;
        }
        if let Some(r) = runtime.filter(|r| *r > 0) {
            seconds = r as f64 / 1000.0;
        }
        if seconds <= 0.0 {
            return Err(Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "unreadable_file", "That disc has no length"));
        }
        let audio_tracks: Vec<Track> =
            info.iter().flat_map(|i| i.audio().enumerate().map(|(n, s)| track(n, s, None))).collect();
        let sub_streams: Vec<&StreamInfo> = info.iter().flat_map(|i| i.subtitles()).collect();
        // Disc tracks are told apart by the ids the disc's own format gives them.
        let audio_id = |ordinal: usize| -> i64 {
            let streams: Vec<&StreamInfo> = info.iter().flat_map(|i| i.audio()).collect();
            let Some(s) = streams.get(ordinal) else { return 0 };
            let same = streams[..ordinal].iter().filter(|o| o.codec == s.codec).count() as i64;
            if !title.dvd {
                return 0x1100 + ordinal as i64;
            }
            match s.codec.as_str() {
                "ac3" | "eac3" => 0x80 + same,
                "dts" => 0x88 + same,
                "pcm_dvd" | "pcm_s16be" | "pcm_s24be" => 0xA0 + same,
                _ => 0xC0 + same,
            }
        };
        let wanted_audio = body.audio_track.and_then(|n| usize::try_from(n).ok());
        let wanted_sub = body.subtitle_track.and_then(|n| usize::try_from(n).ok()).filter(|n| *n < sub_streams.len());
        let burn = body.burn_subtitles == Some(true) && wanted_sub.is_some();
        let media = wms_play::disc::Media {
            kind: "clip".into(),
            container: title.container.into(),
            files: title.listed.iter().map(|f| f.name.clone()).collect(),
            extents: title.extents.clone(),
            video: if title.dvd { 0xE0 } else { 0 },
            audio: wanted_audio.map_or(0, audio_id),
            audio_first: wanted_audio.is_none(),
            subtitle: match (burn, wanted_sub) {
                (true, Some(n)) if title.dvd => 0x20 + n as i64,
                (true, Some(n)) => 0x1200 + n as i64,
                _ => 0,
            },
            duration_sec: seconds,
            ..wms_play::disc::Media::default()
        };
        let from_seg = (start_ms.max(0) as f64 / 1000.0 / DISC_SEGMENT_SEC).floor() as u32;
        let work = engine.dir.join(format!("dvd-{}", id.trim_start_matches("v-")));
        let running = engine.disc.start(&media, &title.listed, &work, from_seg).await.map_err(disc_problem)?;
        let run = Arc::new(DiscRun::new(work, running));
        let stopper: Stopper = {
            let run = run.clone();
            Arc::new(move || {
                let run = run.clone();
                Box::pin(async move { run.stop().await })
            })
        };
        let entry = Entry::new(account, login, How::Disc(run), path.to_path_buf(), playing).stopping(stopper);
        self.playbacks.insert(id.clone(), entry);
        Ok(Playback {
            id: id.clone(),
            kind,
            has_video: true,
            method: PlaybackMethod::Transcode,
            reasons: vec![PlaybackReason {
                code: "disc".to_owned(),
                detail: "A disc is converted as it plays.".to_owned(),
            }],
            url: witty_client_api::Secret::new(address(&id, "master.m3u8")),
            mime_type: HLS_TYPE.to_owned(),
            position_ms: (f64::from(from_seg) * DISC_SEGMENT_SEC * 1000.0) as i64,
            runtime_ms: Some((seconds * 1000.0) as i64),
            audio_track: audio_tracks.first().map(|_| wanted_audio.unwrap_or(0).min(audio_tracks.len() - 1) as i32),
            // Pictures of a disc's subtitles can't be sent as text: they are listed, and drawn in when asked for.
            subtitle_track: burn.then(|| wanted_sub.map_or(0, |n| n as i32)),
            audio_tracks,
            subtitle_tracks: sub_streams.iter().enumerate().map(|(n, s)| track(n, s, None)).collect(),
            chapters: chapters(info.as_ref()),
        }
        .into())
    }

    /// A subtitle track as WebVTT.
    async fn webvtt(&self, entry: &Entry, sub: &Subtitle) -> Result<Vec<u8>, Problem> {
        if !sub.text {
            return Err(Problem::not_found());
        }
        let cannot = || {
            Problem::new(StatusCode::NOT_FOUND, "not_found", "There's nothing here")
                .detail("Those subtitles can't be read.")
        };
        let (path, map) = match &sub.source {
            Source::File(p) => {
                let vtt = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("vtt"));
                let size = tokio::fs::metadata(p).await.map_err(|_| cannot())?.len();
                if vtt && size <= (8 << 20) {
                    return tokio::fs::read(p).await.map_err(|_| cannot());
                }
                (p.clone(), None)
            }
            Source::Stream(n) => (entry.media.clone(), Some(format!("0:s:{n}"))),
        };
        let engine = self.engine()?;
        let mut args = wms_media::proc::args(["-nostdin", "-v", "error"]);
        args.extend(wms_media::file_input(&path));
        if let Some(map) = map {
            args.extend(wms_media::proc::args(["-map", &map]));
        }
        args.extend(wms_media::proc::args(["-f", "webvtt", "-"]));
        let options = wms_media::RunOptions {
            timeout: Some(Duration::from_secs(30)),
            stdout_limit: 8 << 20,
            ..wms_media::RunOptions::default()
        };
        match wms_media::proc::run(&engine.tools.ffmpeg, &args, &options).await {
            Ok(out) if out.success() && !out.stdout.is_empty() => Ok(out.stdout),
            _ => Err(cannot()),
        }
    }

    /// What a file holds, from the scan or, when the scan never read it, from FFmpeg now.
    async fn info_of(&self, file: &lib::MediaFile) -> Result<MediaInfo, Problem> {
        if let Some(info) = &file.info {
            return Ok(info.clone());
        }
        let engine = self.engine()?;
        engine.tools.probe(&file.path).await.map_err(|e| {
            Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "unreadable_file", "That file can't be read")
                .detail(e.to_string())
        })
    }
}

impl PlaybackApi for App {
    async fn start_playback(&self, caller: Caller, item_id: String, body: PlaybackRequest) -> Outcome<Playback> {
        let viewer = caller.viewer()?;
        let item = self.library.item(viewer, number(&item_id)?).await.map_err(library_problem)?;
        let (kind, audio_only) = match item.kind {
            lib::ItemKind::Track => (PlaybackKind::Music, true),
            lib::ItemKind::Movie => (PlaybackKind::Film, false),
            lib::ItemKind::Episode => (PlaybackKind::Episode, false),
            lib::ItemKind::Video | lib::ItemKind::Extra => (PlaybackKind::Clip, false),
            _ => {
                return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "That can't be played")
                    .detail("Only songs, films, episodes and videos play."));
            }
        };
        let files = self.library.media_files(viewer, item.id).await.map_err(library_problem)?;
        let file = files.first().ok_or_else(Problem::not_found)?;
        let saved = self.library.progress(viewer, item.id).await.map_err(library_problem)?;
        // Counted, and refused when the account's time is up.
        let playing = self.core.start_playing(viewer).await.map_err(problem)?;
        let id = new_id()?;
        let runtime = item.runtime_ms;

        if audio_only {
            let info = self.info_of(file).await.ok();
            let start = body.position_ms.unwrap_or_else(|| lib::resume_at(saved, runtime));
            let mime = sound_type(&file.path);
            let audio: Vec<Track> =
                info.iter().flat_map(|i| i.audio().enumerate().map(|(n, s)| track(n, s, None))).take(1).collect();
            let how = How::Direct { path: file.path.clone(), mime };
            let entry = Entry::new(viewer.account.id, viewer.session, how, file.path.clone(), playing);
            self.playbacks.insert(id.clone(), entry);
            return Ok(Playback {
                id: id.clone(),
                kind,
                has_video: false,
                method: PlaybackMethod::Direct,
                reasons: Vec::new(),
                url: witty_client_api::Secret::new(address(&id, "file")),
                mime_type: mime.to_owned(),
                position_ms: start,
                runtime_ms: runtime.or(info.as_ref().and_then(|i| i.duration_ms)),
                audio_track: audio.first().map(|_| 0),
                subtitle_track: None,
                audio_tracks: audio,
                subtitle_tracks: Vec::new(),
                chapters: chapters(info.as_ref()),
            }
            .into());
        }

        if file.path.is_dir() || crate::iso::is_image(&file.path) {
            let start = body.position_ms.unwrap_or_else(|| lib::resume_at(saved, runtime));
            return self
                .start_disc(viewer.account.id, viewer.session, &file.path, runtime, start, kind, playing, id)
                .await;
        }
        let info = self.info_of(file).await?;
        let device: plan::PlaybackDevice = same(&body.device).ok_or_else(|| {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "The device can't be read").field("/device")
        })?;
        // Subtitle tracks: the file's own, then the files beside it.
        let embedded: Vec<&StreamInfo> = info.subtitles().collect();
        let sides = beside(self.library.side_files(viewer, item.id, "subtitle").await.map_err(library_problem)?);
        let wished = body.subtitle_track;
        let wish = match wished {
            Some(n) if n >= 0 && (n as usize) < embedded.len() => SubtitleWish::Track(n as u32),
            Some(_) => SubtitleWish::Off,
            None => SubtitleWish::Auto,
        };
        let sidecar_chosen = wished.and_then(|n| usize::try_from(n).ok()).filter(|n| *n >= embedded.len());
        let request = PlanRequest {
            position_ms: body.position_ms.map(|p| p.max(0) as u64),
            saved: saved.map(|p| SavedProgress {
                position_ms: p.position_ms.max(0) as u64,
                duration_ms: runtime.unwrap_or(0).max(0) as u64,
                watched: p.watched,
            }),
            resume_kind: ResumeKind::Video,
            max_bitrate_kbps: body.max_bitrate_kbps.and_then(|k| u32::try_from(k).ok()),
            audio_track: body.audio_track.and_then(|n| u32::try_from(n).ok()),
            subtitle: wish,
            audio_language: body.audio_language.clone().unwrap_or_default(),
            subtitle_language: body.subtitle_language.clone().unwrap_or_default(),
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
            ..PlanRequest::default()
        };
        let chosen = plan::plan(&info, &device, &request);

        // Every subtitle track, as the player will count them.
        let mut subtitles: Vec<Subtitle> = embedded
            .iter()
            .enumerate()
            .map(|(n, s)| Subtitle { source: Source::Stream(n as u32), text: is_text_subtitle(&s.codec) })
            .collect();
        subtitles.extend(sides.iter().map(|b| Subtitle { source: Source::File(b.path.clone()), text: true }));
        let url_of = |n: usize, text: bool| text.then(|| address(&id, &format!("subtitles/{n}.vtt")));
        let mut subtitle_tracks: Vec<Track> =
            embedded.iter().enumerate().map(|(n, s)| track(n, s, url_of(n, subtitles[n].text))).collect();
        for (k, b) in sides.iter().enumerate() {
            let n = embedded.len() + k;
            subtitle_tracks.push(Track {
                index: i32::try_from(n).unwrap_or(i32::MAX),
                codec: b.path.extension().and_then(|e| e.to_str()).unwrap_or("subrip").to_ascii_lowercase(),
                language: b.language.clone(),
                title: b.title.clone().or_else(|| b.path.file_name().map(|f| f.to_string_lossy().into_owned())),
                channels: None,
                default: b.default,
                forced: b.forced,
                url: url_of(n, true).map(witty_client_api::Secret::new),
            });
        }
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

        let (how, url, mime) = if chosen.method == Method::Direct {
            let mime = video_type(&file.path);
            (How::Direct { path: file.path.clone(), mime }, address(&id, "file"), mime)
        } else {
            let engine = self.engine()?;
            if duration_ms <= 0 {
                return Err(Problem::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "unreadable_file",
                    "That file has no length",
                )
                .detail("The server can't tell how long it is, so it can't convert it."));
            }
            let checked = wms_guard::check(&file.path, Some(&info)).map_err(protected)?;
            // The parts of a film, each looked at by the guard, are joined by a list that FFmpeg reads.
            let mut list = None;
            let input = if files.len() > 1 {
                let mut text = String::from("ffconcat version 1.0\n");
                for part in &files {
                    let part_info = self.info_of(part).await?;
                    let ok = wms_guard::check(&part.path, Some(&part_info)).map_err(protected)?;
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
                list = Some(path.clone());
                Input::parts(wms_guard::check(&path, None).map_err(protected)?)
            } else {
                Input::file(checked)
            };
            let hdr = if info.video().and_then(|v| v.video.as_ref()).and_then(|v| v.color_transfer.as_deref())
                == Some("arib-std-b67")
            {
                HdrRange::Hlg
            } else {
                HdrRange::Pq
            };
            let mut spec = Spec::from_plan(&id, input, duration_ms as f64 / 1000.0, &chosen, hdr);
            spec.quality.hw.clone_from(&engine.hardware);
            spec.item_id = item.id;
            if let Some(v) = info.video() {
                spec.video_codec = v.codec.clone();
                if let Some(f) = &v.video {
                    spec.height = Some(f.height);
                    spec.pix_fmt = f.pixel_format.clone().unwrap_or_default();
                }
            }
            if chosen.burns_subtitles() {
                if let Some(t) = chosen.subtitle_track {
                    let text = embedded.get(t.ordinal as usize).is_some_and(|s| is_text_subtitle(&s.codec));
                    spec = spec.with_burn(Burn { index: t.ordinal, text, file: None });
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
            // A robust stream is a ladder: one conversion for each step, which the master playlist lists.
            let ladder = chosen.stream.ladder.as_ref().filter(|l| l.rungs.len() > 1 && !spec.growing);
            let mut specs: Vec<Spec> = Vec::new();
            let mut start = 0;
            if let Some(l) = ladder {
                start = l.start;
                for (k, r) in l.rungs.iter().enumerate() {
                    let mut step = spec.clone();
                    step.id = format!("{id}-{k}");
                    step.group = Some(id.clone());
                    step.max_height = Some(r.height);
                    step.video_bitrate = Some(format!("{}k", r.kbps.saturating_sub(LADDER_AUDIO_KBPS).max(100)));
                    step.quality.capped = true;
                    let height = if src_h > 0 { r.height.min(src_h) } else { r.height };
                    step.variant = Some(Variant {
                        bandwidth_kbps: r.kbps,
                        width: width_for(height),
                        height,
                        subtitles: shown.clone(),
                        ..Variant::default()
                    });
                    specs.push(step);
                }
            } else {
                let height = spec.out_height();
                spec.variant = Some(Variant {
                    bandwidth_kbps: chosen.max_total_kbps.unwrap_or(0),
                    width: width_for(height),
                    height,
                    subtitles: shown,
                    ..Variant::default()
                });
                specs.push(spec);
            }
            let ids: Vec<String> = specs.iter().map(|s| s.id.clone()).collect();
            for step in specs {
                if let Err(e) = engine.sessions.ensure(step).await {
                    for made in &ids {
                        engine.sessions.stop(made).await;
                    }
                    return Err(hls_problem(e));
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
                .subtitles(subtitles, renditions.iter().map(|(n, _)| *n).collect())
                .rungs(ids, start)
                .list(list)
                .stopping(stopper);
            self.playbacks.insert(id.clone(), entry);
            return Ok(Playback {
                id: id.clone(),
                kind,
                has_video,
                method,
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
            }
            .into());
        };
        let entry = Entry::new(viewer.account.id, viewer.session, how, file.path.clone(), playing)
            .subtitles(subtitles, Vec::new());
        self.playbacks.insert(id.clone(), entry);
        Ok(Playback {
            id,
            kind,
            has_video,
            method,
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
        }
        .into())
    }

    async fn stop_playback(&self, caller: Caller, playback_id: String, query: StopPlaybackQuery) -> Outcome<()> {
        let viewer = caller.viewer()?;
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
        let How::Direct { path, mime } = &entry.how else { return Err(Problem::not_found()) };
        let hold = ranged::Hold { core: self.core.clone(), login: entry.login, cut: Some(entry.cut.subscribe()) };
        Ok(ranged::serve(path, mime, caller.range(), Some(entry.playing.clone()), Some(hold)).await?.into())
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
                () = entry.playing.ended() => return Err(hls_problem(HlsError::NotAllowed)),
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
            let mut response = ranged::serve(&path, "video/mp4", caller.range(), None, None).await?;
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
            path = wait => path.map_err(hls_problem)?,
            () = entry.playing.ended() => return Err(hls_problem(HlsError::NotAllowed)),
        };
        let mut response = ranged::serve(&path, "video/mp4", caller.range(), None, None).await?;
        response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        Ok(response.into())
    }

    async fn get_playback_subtitles(&self, _: Caller, playback_id: String, file: String) -> Outcome<Response> {
        let entry = self.playback(&playback_id).await?;
        let (stem, kind) = file.rsplit_once('.').ok_or_else(Problem::not_found)?;
        let n: usize = stem.parse().map_err(|_| Problem::not_found())?;
        let sub = entry.subtitles.get(n).ok_or_else(Problem::not_found)?;
        match kind {
            "vtt" => {
                let vtt = self.webvtt(&entry, sub).await?;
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
        let w = session.work();
        Ok(PlaybackWork {
            work: PlaybackEncoder {
                encoder: w.encoder,
                gpu_encode: w.gpu_encode,
                gpu_decode: w.gpu_decode,
                gpu_tone_map: w.gpu_tone_map,
                hdr_left: w.hdr_left,
                running: w.running,
            },
            pace: pace(session.pace()),
        }
        .into())
    }

    async fn list_playback_profiles(&self, _: Caller) -> Outcome<PlaybackProfiles> {
        let profiles = plan::presets()
            .into_iter()
            .filter_map(|p| {
                Some(PlaybackProfile { id: p.id.to_owned(), name: p.name.to_owned(), device: same(&p.device)? })
            })
            .collect();
        Ok(PlaybackProfiles { profiles }.into())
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
        let mut response = Response::new(Body::from_stream(body));
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(total));
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        // Zeros would shrink to nothing, and that would measure nothing.
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("identity"));
        Ok(response.into())
    }
}

fn chapters(info: Option<&MediaInfo>) -> Vec<PlaybackChapter> {
    info.map(|i| {
        i.chapters
            .iter()
            .map(|c| PlaybackChapter { start_ms: c.start_ms, end_ms: c.end_ms, title: c.title.clone() })
            .collect()
    })
    .unwrap_or_default()
}
