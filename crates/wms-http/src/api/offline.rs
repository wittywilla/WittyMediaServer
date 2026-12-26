// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Copies of titles to keep on a device: the sizes, asking for one, fetching it, and renewing the licence.

use std::path::PathBuf;
use std::sync::Arc;

use axum::{body::Body, response::Response};
use bytes::Bytes;
use http::{HeaderMap, HeaderValue, StatusCode, header};
use wms_api::{Outcome, Problem, server::OfflineApi};
use wms_core::Feature;
use wms_library::ItemFile;
use wms_media::places::Patches;
use wms_play::plan::presets_for_source;

use super::*;
use crate::{
    App, Caller,
    offline::{Job, LICENCE, Sound, Where, read_part},
};

/// How much of a file is read at a time when it is sent.
const CHUNK: u64 = 256 * 1024;

/// What a title's file says about its picture and rate: lines, width, and kbit/s, 0 when not known.
fn facts(file: &ItemFile) -> (u32, u32, u32) {
    let video = file.info.as_ref().and_then(|i| i.video()).and_then(|s| s.video.as_ref());
    let (width, height) = video.map_or((0, 0), |v| (v.width, v.height));
    let from_probe = file.info.as_ref().and_then(|i| i.bitrate).filter(|b| *b > 0).map(|b| b / 1000);
    let from_size = (file.runtime_sec > 1.0).then(|| (file.size as f64 * 8.0 / 1000.0 / file.runtime_sec) as i64);
    let kbps = from_probe.or(from_size).map_or(0, |k| u32::try_from(k).unwrap_or(u32::MAX));
    (width, height, kbps)
}

/// The rates sound is kept at, in kbit/s.
const SOUND_KBPS: [u32; 3] = [96, 160, 256];

/// Whether a title is only heard: a song, a chapter or an episode, or anything else with sound and no moving picture.
fn heard(file: &ItemFile) -> bool {
    file.kind == wms_library::ItemKind::Track
        || file.info.as_ref().is_some_and(|i| i.video().is_none() && i.audio().next().is_some())
}

/// The rates to offer for sound: those below the file's own, all of them when that isn't known.
fn sound_rates(file: &ItemFile) -> impl Iterator<Item = u32> {
    let stream = file.info.as_ref().and_then(|i| i.audio().next()).and_then(|s| s.bitrate).filter(|b| *b > 0);
    let own = stream.map_or_else(|| facts(file).2, |b| u32::try_from(b / 1000).unwrap_or(u32::MAX));
    SOUND_KBPS.into_iter().filter(move |kbps| own == 0 || *kbps < own)
}

/// What a copy of sound keeps of the file.
fn sound_of(file: &ItemFile) -> Sound {
    let Some(info) = &file.info else { return Sound::default() };
    Sound {
        cover: info.cover().map(|s| (s.index, matches!(s.codec.as_str(), "mjpeg" | "png"))),
        tags_on_stream: info.container.split(',').any(|c| c == "ogg"),
        down_mix: info.audio().next().and_then(|s| s.audio.as_ref()).is_some_and(|a| a.channels > 2),
    }
}

/// How long a title is, from the library or else from its file.
fn seconds_of(file: &ItemFile) -> f64 {
    if file.runtime_sec > 0.0 {
        return file.runtime_sec;
    }
    file.info.as_ref().and_then(|i| i.duration_ms).map_or(0.0, |ms| ms as f64 / 1000.0)
}

/// The quality name copies of a size go by, which is also the name of the file.
fn quality_of(label: &str) -> String {
    label.to_ascii_lowercase()
}

fn bytes_of(kbps: u32, seconds: f64) -> i64 {
    (f64::from(kbps) * 1000.0 / 8.0 * seconds.max(0.0)) as i64
}

fn licence_ends() -> String {
    when(jiff::Timestamp::now().as_second() + i64::try_from(LICENCE.as_secs()).unwrap_or(i64::MAX))
}

fn copy(here: Where, url: String) -> OfflineCopy {
    let none = OfflineCopy {
        state: OfflineState::Queued,
        progress: None,
        position: None,
        url: None,
        bytes: None,
        licence_ends_at: None,
        reason: None,
    };
    match here {
        Where::Ready(bytes) => OfflineCopy {
            state: OfflineState::Ready,
            url: Some(url),
            bytes: i64::try_from(bytes).ok(),
            licence_ends_at: Some(licence_ends()),
            ..none
        },
        Where::Making(progress) => OfflineCopy { state: OfflineState::Making, progress: Some(progress), ..none },
        Where::Queued(n) => OfflineCopy { position: i32::try_from(n).ok(), ..none },
        Where::Failed(why) => OfflineCopy { state: OfflineState::Failed, reason: Some(why.to_owned()), ..none },
        Where::Nowhere => none,
    }
}

fn url_of(item: i64, quality: &str) -> String {
    format!("/api/v2/offline/items/{item}/copies/{quality}")
}

impl App {
    async fn offline_file(&self, caller: &Caller, item: &str) -> Result<(i64, ItemFile), Problem> {
        let viewer = caller.viewer()?;
        viewer.may(Feature::Downloads).map_err(problem)?;
        let id = number(item)?;
        self.library.item(viewer, id).await.map_err(library_problem)?;
        if !self
            .library
            .allowed(&viewer.limits.without_lent(), vec![id])
            .await
            .map_err(library_problem)?
            .contains(&true)
        {
            // A copy would outlast what was given.
            return Err(Problem::forbidden().detail("This is yours for a while only, so no copy of it can be kept."));
        }
        self.check_player(viewer, id).await?;
        self.bring_if_far(viewer, id).await?;
        let file = self.library.item_file(viewer, id).await.map_err(library_problem)?.ok_or_else(Problem::not_found)?;
        Ok((id, file))
    }
}

/// The bit rate of the sound made of a MIDI song or a tune: a SID tune has one channel, the others two.
fn made_kbps(path: &str) -> u32 {
    if wms_tunes::family(std::path::Path::new(path)) == Some(wms_tunes::Family::Sid) { 706 } else { 1411 }
}

impl OfflineApi for App {
    async fn get_offline_sizes(&self, caller: Caller, item_id: String) -> Outcome<OfflineSizes> {
        let (_, mut file) = self.offline_file(&caller, &item_id).await?;
        if file.info.is_none()
            && let Some(Ok(info)) = self.scan()?.probe(std::path::Path::new(&file.path)).await
        {
            file.info = Some(info);
        }
        let midi = crate::midi::is_made(std::path::Path::new(&file.path));
        let (width, height, kbps) = facts(&file);
        let mut sizes = vec![OfflineSize {
            quality: "original".into(),
            label: "Original".into(),
            // A MIDI song or a tune is kept as sound: 16-bit at 44.1 kHz.
            bytes: if midi {
                bytes_of(made_kbps(&file.path), file.runtime_sec)
            } else {
                i64::try_from(file.size).unwrap_or(i64::MAX)
            },
            max_bitrate_kbps: None,
            ready: true,
        }];
        let offline = self.scan()?.offline();
        let id = number(&item_id)?;
        // Nothing to make copies with: only the file as it is.
        if offline.can_make() && !midi && heard(&file) {
            for kbps in sound_rates(&file) {
                let quality = format!("{kbps}k");
                let ready = match offline.status(id, &quality) {
                    Where::Ready(bytes) => Some(bytes),
                    _ => None,
                };
                sizes.push(OfflineSize {
                    bytes: ready
                        .map_or_else(|| bytes_of(kbps, seconds_of(&file)), |b| i64::try_from(b).unwrap_or(i64::MAX)),
                    max_bitrate_kbps: i32::try_from(kbps).ok(),
                    ready: ready.is_some(),
                    label: format!("{kbps} kbps"),
                    quality,
                });
            }
        } else if offline.can_make() && !midi && file.kind != wms_library::ItemKind::Photo {
            for preset in presets_for_source(width, height, kbps) {
                let quality = quality_of(preset.name);
                let ready = match offline.status(id, &quality) {
                    Where::Ready(bytes) => Some(bytes),
                    _ => None,
                };
                sizes.push(OfflineSize {
                    bytes: ready.map_or_else(
                        || bytes_of(preset.kbps, file.runtime_sec),
                        |b| i64::try_from(b).unwrap_or(i64::MAX),
                    ),
                    max_bitrate_kbps: i32::try_from(preset.kbps).ok(),
                    ready: ready.is_some(),
                    label: preset.name.into(),
                    quality,
                });
            }
        }
        Ok(OfflineSizes { sizes }.into())
    }

    async fn keep_offline(&self, caller: Caller, item_id: String, body: KeepOffline) -> Outcome<OfflineCopy> {
        let (id, mut file) = self.offline_file(&caller, &item_id).await?;
        let viewer = caller.viewer()?;
        let midi = crate::midi::is_made(std::path::Path::new(&file.path));
        if body.quality == "original" {
            let url = url_of(id, "original");
            let size = if midi {
                let wav = self.midi_wav(std::path::Path::new(&file.path)).await?;
                std::fs::metadata(wav).map_err(|_| Problem::not_found())?.len()
            } else if file.kind == wms_library::ItemKind::Photo {
                let sent = self.picture_file_for(viewer, PathBuf::from(&file.path)).await?;
                std::fs::metadata(sent).map_err(|_| Problem::not_found())?.len()
            } else {
                let may_see = viewer.limits.can(Feature::SeePlaces);
                super::places::download_of(may_see, std::path::Path::new(&file.path)).await?;
                file.size
            };
            return Ok(copy(Where::Ready(size), url).into());
        }
        let invalid = || {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That isn't a size this title can be kept in")
                .detail("Ask for one of the sizes getOfflineSizes gives.")
                .field("/quality")
        };
        if midi {
            return Err(invalid());
        }
        let offline = self.scan()?.offline();
        if !offline.can_make() {
            return Err(Problem::new(StatusCode::CONFLICT, "no_ffmpeg", "FFmpeg isn't installed")
                .detail("Copies in other sizes than the original are made with FFmpeg."));
        }
        if file.info.is_none()
            && let Some(Ok(info)) = self.scan()?.probe(std::path::Path::new(&file.path)).await
        {
            file.info = Some(info);
        }
        let (width, height, kbps) = facts(&file);
        let (height, kbps, sound) = if heard(&file) {
            let rate = sound_rates(&file).find(|k| format!("{k}k") == body.quality).ok_or_else(invalid)?;
            (0, rate, Some(sound_of(&file)))
        } else {
            let preset = presets_for_source(width, height, kbps)
                .into_iter()
                .find(|p| quality_of(p.name) == body.quality)
                .ok_or_else(invalid)?;
            (preset.height, preset.kbps, None)
        };
        // The copy is shared, so no subtitle track that says where it was recorded goes into it.
        let held = super::places::place_in(false, std::path::Path::new(&file.path)).await?;
        let said = match held {
            wms_media::places::Found::Withheld(said) => said.unwrap_or_default(),
            _ => Arc::default(),
        };
        let job = Job {
            accounts: vec![viewer.account.id],
            item: id,
            quality: body.quality.clone(),
            subtitles: file
                .info
                .iter()
                .flat_map(|i| &i.streams)
                .filter(|s| s.kind == wms_media::StreamKind::Subtitle && wms_scan::subtitles::text_codec(&s.codec))
                .filter(|s| !said.contains(&s.index))
                .map(|s| s.index)
                .collect(),
            source: PathBuf::from(&file.path),
            runtime: seconds_of(&file),
            height,
            kbps,
            sound,
        };
        if !viewer.limits.can(Feature::SeePlaces) {
            offline.drop_placed(id);
        }
        let here = offline.ask(job);
        Ok(copy(here, url_of(id, &body.quality)).into())
    }

    async fn get_offline_file(&self, caller: Caller, item_id: String, quality: String) -> Outcome<Response> {
        let (id, file) = self.offline_file(&caller, &item_id).await?;
        let mut mime = match (heard(&file), quality == "original") {
            (false, _) => "video/mp4",
            (true, false) => "audio/mp4",
            (true, true) => super::stream::sound_type(std::path::Path::new(&file.path)),
        };
        let may_see = caller.viewer()?.limits.can(Feature::SeePlaces);
        let mut written = None;
        let path = if quality == "original" && crate::midi::is_made(std::path::Path::new(&file.path)) {
            mime = "audio/wav";
            self.midi_wav(std::path::Path::new(&file.path)).await?
        } else if quality == "original" && file.kind == wms_library::ItemKind::Photo {
            mime = super::playing_extra::photo_type(std::path::Path::new(&file.path));
            self.picture_file_for(caller.viewer()?, PathBuf::from(&file.path)).await?
        } else if quality == "original" {
            let path = PathBuf::from(&file.path);
            written = super::places::download_of(may_see, &path).await?;
            path
        } else {
            let offline = self.scan()?.offline();
            if !quality.chars().all(|c| c.is_ascii_alphanumeric())
                || !matches!(offline.status(id, &quality), Where::Ready(_))
            {
                return Err(Problem::not_found().detail("That copy isn't made."));
            }
            let path = offline.path(id, &quality);
            written = super::places::download_of(may_see, &path).await?;
            path
        };
        let size = std::fs::metadata(&path).map_err(|_| Problem::not_found())?.len();
        send_range_written(path, size, caller.range.as_deref(), mime, written)
    }

    async fn get_offline_copy(&self, caller: Caller, item_id: String, quality: String) -> Outcome<OfflineCopy> {
        let (id, file) = self.offline_file(&caller, &item_id).await?;
        let url = url_of(id, &quality);
        if quality == "original" {
            // The file as it is needs no making.
            return Ok(copy(Where::Ready(file.size), url).into());
        }
        let here = match quality.chars().all(|c| c.is_ascii_alphanumeric()) {
            true => self.scan()?.offline().status(id, &quality),
            false => Where::Nowhere,
        };
        if here == Where::Nowhere {
            return Err(Problem::not_found().detail("That copy isn't made."));
        }
        let mut found = copy(here, url);
        let words = caller.words(&self.core);
        found.reason.iter_mut().for_each(|r| words.put(r));
        Ok(found.into())
    }

    async fn cancel_offline_copy(&self, caller: Caller, item_id: String, quality: String) -> Outcome<()> {
        let (id, _) = self.offline_file(&caller, &item_id).await?;
        let viewer = caller.viewer()?;
        if !self.scan()?.offline().give_up(id, &quality, viewer.account.id, viewer.is_admin()) {
            return Err(Problem::not_found().detail("That copy isn't being prepared for you."));
        }
        Ok(().into())
    }

    async fn renew_offline(&self, caller: Caller, body: RenewOffline) -> Outcome<OfflineRenewals> {
        // Without what is lent for a while: a copy would outlast it.
        let mut viewer = caller.viewer()?.clone();
        viewer.limits = viewer.limits.without_lent();
        let viewer = &viewer;
        let allowed = viewer.limits.can(Feature::Downloads);
        let may_see = viewer.limits.can(Feature::SeePlaces);
        let mut items = Vec::with_capacity(body.items.len());
        for text in body.items {
            let kept = match (allowed, number(&text)) {
                (true, Ok(id)) => {
                    matches!(self.library.item_file(viewer, id).await, Ok(Some(_)))
                        && self.check_player(viewer, id).await.is_ok()
                }
                _ => false,
            };
            // A copy made before places were left out of them is made again when it is next asked for.
            if let (false, Ok(id), Ok(scan)) = (may_see, number(&text), self.scan()) {
                scan.offline().drop_placed(id);
            }
            items.push(OfflineRenewal { licence_ends_at: kept.then(licence_ends), revoked: !kept, item_id: text });
        }
        Ok(OfflineRenewals { items }.into())
    }
}

/// Sends a file, or the part of it a `Range` asked for, reading it a piece at a time so a film is never held whole.
pub(super) fn send_range(path: PathBuf, size: u64, range: Option<&str>, mime: &'static str) -> Outcome<Response> {
    send_range_written(path, size, range, mime, None)
}

/// [`send_range`], with `written` standing in for some of the file's bytes.
pub(super) fn send_range_written(
    path: PathBuf,
    size: u64,
    range: Option<&str>,
    mime: &'static str,
    written: Option<Arc<Patches>>,
) -> Outcome<Response> {
    let mut headers = HeaderMap::new();
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
    let unsatisfiable = || {
        let mut h = HeaderMap::new();
        if let Ok(v) = HeaderValue::from_str(&format!("bytes */{size}")) {
            h.insert(header::CONTENT_RANGE, v);
        }
        (StatusCode::RANGE_NOT_SATISFIABLE, h).into_response_parts()
    };
    let (status, start, end) = match range.map(parse_range) {
        None => (StatusCode::OK, 0, size.saturating_sub(1)),
        Some(Some((from, to))) => {
            let (start, end) = match (from, to) {
                (Some(a), Some(b)) => (a, b.min(size.saturating_sub(1))),
                (Some(a), None) => (a, size.saturating_sub(1)),
                (None, Some(n)) => (size.saturating_sub(n), size.saturating_sub(1)),
                (None, None) => return Ok(unsatisfiable().into()),
            };
            if size == 0 || start > end || start >= size {
                return Ok(unsatisfiable().into());
            }
            (StatusCode::PARTIAL_CONTENT, start, end)
        }
        // A range that isn't one bytes can give is answered with everything, as the standard allows.
        Some(None) => (StatusCode::OK, 0, size.saturating_sub(1)),
    };
    let length = if size == 0 { 0 } else { end - start + 1 };
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    if status == StatusCode::PARTIAL_CONTENT
        && let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{size}"))
    {
        headers.insert(header::CONTENT_RANGE, v);
    }
    if written.is_some()
        && let Ok(v) = HeaderValue::from_str(&format!("\"{size:x}-noplace\""))
    {
        headers.insert(header::ETAG, v);
    }
    let path = Arc::new(path);
    let stream = futures_util::stream::unfold((start, length), move |(at, left)| {
        let path = Arc::clone(&path);
        let written = written.clone();
        async move {
            if left == 0 {
                return None;
            }
            let want = left.min(CHUNK) as usize;
            let read = tokio::task::spawn_blocking(move || read_part(&path, at, want)).await;
            match read {
                Ok(Ok(mut bytes)) if !bytes.is_empty() => {
                    if let Some(written) = &written {
                        written.apply(at, &mut bytes);
                    }
                    let n = bytes.len() as u64;
                    Some((Ok::<_, std::io::Error>(Bytes::from(bytes)), (at + n, left - n)))
                }
                Ok(Ok(_)) => None,
                Ok(Err(e)) => Some((Err(e), (at, 0))),
                Err(e) => Some((Err(std::io::Error::other(e)), (at, 0))),
            }
        }
    });
    // Fused, as every stream of this kind here: one asked again after its end would panic.
    let mut response = Response::new(Body::from_stream(futures_util::StreamExt::fuse(stream)));
    *response.status_mut() = status;
    *response.headers_mut() = headers;
    Ok(response.into())
}

/// `bytes=a-b`, `bytes=a-` or `bytes=-n`. `None` for anything else, and for several ranges.
fn parse_range(text: &str) -> Option<(Option<u64>, Option<u64>)> {
    let spec = text.trim().strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    let num = |s: &str| if s.is_empty() { Some(None) } else { s.parse().ok().map(Some) };
    Some((num(a)?, num(b)?))
}

trait IntoParts {
    fn into_response_parts(self) -> Response;
}

impl IntoParts for (StatusCode, HeaderMap) {
    fn into_response_parts(self) -> Response {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = self.0;
        *response.headers_mut() = self.1;
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What sends an answer may ask once more after its end. That is the end again, for a whole file and for a piece.
    #[tokio::test]
    #[allow(clippy::unwrap_used)]
    async fn a_file_that_has_been_sent_can_be_asked_for_more() {
        use futures_util::StreamExt as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.m4a");
        std::fs::write(&path, [7u8; 1000]).unwrap();
        for (range, size) in [(None, 1000), (Some("bytes=10-109"), 100)] {
            let Ok(answer) = send_range(path.clone(), 1000, range, "audio/mp4") else { panic!("no answer") };
            let mut body = wms_api::rt::raw(answer).into_body().into_data_stream();
            assert_eq!(body.next().await.unwrap().unwrap().len(), size);
            assert!(body.next().await.is_none());
            assert!(body.next().await.is_none(), "and again");
        }
    }
}
