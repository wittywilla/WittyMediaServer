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
    hls::{Burn, HdrRange, HlsError, Input, Meaning, Rendition, Spec, Variant},
    plan::{self, Method, PlanRequest, ResumeKind, SavedProgress, SubtitleDelivery, SubtitleWish},
};

use super::{ranged, stream::sound_type, *};
use crate::{
    App, Caller,
    play::{Engine, Entry, How, Source, Subtitle, new_id},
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
        Meaning::Retry => Problem::new(StatusCode::SERVICE_UNAVAILABLE, "busy", "The server is still making this part")
            .detail(words)
            .retry_after(Duration::from_secs(2)),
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

fn unavailable() -> Problem {
    Problem::new(StatusCode::SERVICE_UNAVAILABLE, "no_ffmpeg", "This server can't convert video")
        .detail("FFmpeg wasn't found when the server started.")
}

fn pace(p: wms_play::hls::Pace) -> PlaybackPace {
    PlaybackPace {
        speed: p.speed,
        rate: p.rate,
        lead_seconds: p.lead_sec,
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

impl App {
    fn engine(&self) -> Result<&Arc<Engine>, Problem> {
        self.engine.as_ref().ok_or_else(unavailable)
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
                    .detail("Only songs, films, episodes and videos play.")
                    .into());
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
            let entry = Entry::new(viewer.account.id, how, file.path.clone(), Vec::new(), Vec::new(), playing);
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
        let duration_ms = runtime.or(info.duration_ms).unwrap_or(0);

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
                .detail("The server can't tell how long it is, so it can't convert it.")
                .into());
            }
            let checked = wms_guard::check(&file.path, Some(&info)).map_err(|e| {
                Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "protected", "That file can't be played")
                    .detail(e.to_string())
            })?;
            let hdr = if info.video().and_then(|v| v.video.as_ref()).and_then(|v| v.color_transfer.as_deref())
                == Some("arib-std-b67")
            {
                HdrRange::Hlg
            } else {
                HdrRange::Pq
            };
            let mut spec = Spec::from_plan(&id, Input::file(checked), duration_ms as f64 / 1000.0, &chosen, hdr);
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
            if chosen.subtitle.delivery == SubtitleDelivery::Hls {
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
            spec.variant = Some(Variant {
                bandwidth_kbps: chosen.max_total_kbps.unwrap_or(0),
                width: 0,
                height: spec.out_height(),
                subtitles: renditions.iter().map(|(_, r)| r.clone()).collect(),
                ..Variant::default()
            });
            engine.sessions.ensure(spec).await.map_err(hls_problem)?;
            let entry = Entry::new(
                viewer.account.id,
                How::Hls,
                file.path.clone(),
                subtitles,
                renditions.iter().map(|(n, _)| *n).collect(),
                playing,
            )
            .watch(&id, &engine.sessions);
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
        let entry = Entry::new(viewer.account.id, how, file.path.clone(), subtitles, Vec::new(), playing);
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
        let entry = self.playbacks.get(&playback_id)?;
        if entry.account != viewer.account.id && !viewer.is_admin() {
            return Err(Problem::not_found());
        }
        if let (Some(engine), How::Hls) = (&self.engine, &entry.how) {
            let key = viewer.account.id.to_string();
            if query.gone == Some(true) {
                // A page going away: another may open the same playback in a moment, so wait before ending it.
                engine.sessions.leave_soon(&playback_id, &key);
                return Ok(().into());
            }
            engine.sessions.stop(&playback_id).await;
        }
        self.playbacks.remove(&playback_id);
        Ok(().into())
    }

    async fn get_playback_file(&self, caller: Caller, playback_id: String) -> Outcome<Response> {
        let entry = self.playbacks.get(&playback_id)?;
        let How::Direct { path, mime } = &entry.how else { return Err(Problem::not_found()) };
        Ok(ranged::serve(path, mime, caller.range(), Some(entry.playing.clone())).await?.into())
    }

    async fn get_playback_master(&self, _: Caller, playback_id: String) -> Outcome<Response> {
        let (entry, session) = self.hls(&playback_id)?;
        session.see(&entry.account.to_string());
        let text = session.master_playlist("playlist.m3u8", |i| {
            format!("subtitles/{}.m3u8", entry.renditions.get(i).copied().unwrap_or(i))
        });
        Ok(text_answer(HLS_TYPE, text).into())
    }

    async fn get_playback_playlist(&self, _: Caller, playback_id: String) -> Outcome<Response> {
        let (entry, session) = self.hls(&playback_id)?;
        session.see(&entry.account.to_string());
        let piece = |n: u32| format!("segments/{n}{}", wms_play::hls::SEGMENT_EXT);
        let text = if session.spec().growing {
            let name = |n: Option<u32>| n.map_or_else(|| "segments/init.mp4".to_owned(), piece);
            tokio::select! {
                text = session.growing_playlist(name) => text.map_err(hls_problem)?,
                () = entry.playing.ended() => return Err(hls_problem(HlsError::NotAllowed)),
            }
        } else {
            session.playlist("segments/init.mp4", piece)
        };
        Ok(text_answer(HLS_TYPE, text).into())
    }

    async fn get_playback_segment(&self, caller: Caller, playback_id: String, segment: String) -> Outcome<Response> {
        let (entry, session) = self.hls(&playback_id)?;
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
        let mut response = ranged::serve(&path, "video/mp4", caller.range(), None).await?;
        response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        Ok(response.into())
    }

    async fn get_playback_subtitles(&self, _: Caller, playback_id: String, file: String) -> Outcome<Response> {
        let entry = self.playbacks.get(&playback_id)?;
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
                let (_, session) = self.hls(&playback_id)?;
                Ok(text_answer(HLS_TYPE, session.subtitle_playlist(&format!("{n}.vtt"))).into())
            }
            _ => Err(Problem::not_found()),
        }
    }

    async fn set_playback_rate(&self, _: Caller, playback_id: String, body: PlaybackRate) -> Outcome<PlaybackPace> {
        if !(body.rate > 0.0 && body.rate <= 100.0) {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right")
                .detail("The rate has to be above 0 and up to 100.")
                .field("/rate")
                .into());
        }
        let (_, session) = self.hls(&playback_id)?;
        session.set_rate(body.rate);
        Ok(pace(session.pace()).into())
    }

    async fn get_playback_work(&self, _: Caller, playback_id: String) -> Outcome<PlaybackWork> {
        let (_, session) = self.hls(&playback_id)?;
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

impl App {
    /// The playback at an address, and the session that converts it.
    fn hls(&self, id: &str) -> Result<(Arc<Entry>, Arc<wms_play::hls::Session>), Problem> {
        let entry = self.playbacks.get(id)?;
        if !matches!(entry.how, How::Hls) {
            return Err(Problem::not_found());
        }
        let session = self.engine()?.sessions.get(id);
        // The session may have been swept after a long rest: the playback is over with it.
        let Some(session) = session else {
            self.playbacks.remove(id);
            return Err(Problem::not_found());
        };
        Ok((entry, session))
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
