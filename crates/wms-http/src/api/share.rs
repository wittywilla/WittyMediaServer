// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Share links: making and ending them, and what a visitor with a link's secret gets.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, UNIX_EPOCH},
};

use axum::response::{IntoResponse, Response};
use http::{HeaderName, HeaderValue, header};
use wms_api::{Outcome, Problem, server::ShareApi};
use wms_library::MediaFile;
use wms_media::{MediaInfo, proc as run};
use wms_play::{
    hls::{HdrRange, Session, Spec},
    plan::{self, Plan, PlanRequest, SubtitleWish},
};
use wms_share::{Draft, Kind, Link, Opened, Shares};

use super::offline::send_range;
use super::playback::{allowed_hardware, busy, hls_problem, picture_filter, text_answer};
use super::*;
use crate::{App, Caller, play::PlayRules, shared_streams};

/// What a playlist is sent as.
const HLS_TYPE: &str = "application/vnd.apple.mpegurl";

/// What a visitor is told about a video that can't be played from a link. It doesn't say why.
const UNPLAYABLE: &str = "This video can't be played from a share link.";

/// An error from the share rules, as the contract says it.
pub(super) fn share_problem(error: wms_share::Error) -> Problem {
    match error {
        wms_share::Error::NotFound => Problem::not_found(),
        wms_share::Error::Core(error) => problem(error),
        wms_share::Error::Library(error) => library_problem(error),
        wms_share::Error::Invalid { field, message } => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
                .detail(message)
                .field(field)
        }
        wms_share::Error::Conflict(words) => {
            Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now").detail(words)
        }
        other => Problem::internal(&other),
    }
}

fn kind_of(kind: Kind) -> ShareKind {
    match kind {
        Kind::Item => ShareKind::Item,
        Kind::Photos => ShareKind::Photos,
    }
}

pub(super) fn share(link: Link) -> Share {
    Share {
        id: link.id.to_string(),
        kind: kind_of(link.kind),
        title: link.title,
        items: i32::try_from(link.items).unwrap_or(i32::MAX),
        allow_download: link.allow_download,
        created_at: when(link.created_at),
        expires_at: link.expires_at.map(when),
        opened: i32::try_from(link.opened).unwrap_or(i32::MAX),
        by: ShareMaker { id: link.account.to_string(), name: link.account_name },
    }
}

/// The address under a link's secret. A secret that opened a link holds nothing that needs escaping.
fn url_of(secret: &str, item: i64, what: &str) -> String {
    format!("/api/v2/shared/{secret}/items/{item}/{what}")
}

/// A file as a visitor gets it: kept by nobody in between (as [`send_range`] says), listed by no search engine.
fn file(path: PathBuf, size: u64, range: Option<&str>, content_type: &'static str) -> Outcome<Response> {
    let answer = send_range(path, size, range, content_type)?;
    Ok(answer.header(HeaderName::from_static("x-robots-tag"), HeaderValue::from_static("noindex")))
}

impl App {
    pub(super) fn share_links(&self) -> Result<&Shares, Problem> {
        self.shares.as_ref().ok_or_else(|| unavailable("Share links aren't available on this server"))
    }

    async fn shared(&self, caller: &Caller, secret: &str) -> Result<(&Shares, Opened), Problem> {
        let shares = self.share_links()?;
        let link = shares.open(caller.origin.address, secret).await.map_err(share_problem)?;
        Ok((shares, link))
    }

    /// The file of a shared video, when it can be sent as it is.
    async fn shared_clip(
        &self,
        shares: &Shares,
        link: &Opened,
        id: i64,
    ) -> Result<Option<wms_share::ClipFile>, Problem> {
        let mut clip = shares.clip(link, id).await.map_err(share_problem)?;
        if clip.info.is_none() {
            let path: &Path = clip.path();
            if let Some(Ok(info)) = self.scan()?.probe(path).await {
                clip.info = Some(info);
            }
        }
        shares.as_it_is(clip).await.map_err(share_problem)
    }
}

impl App {
    /// What a link's page tells a messenger: only what the link shows anyone who opens it, and nothing for a link that
    /// doesn't stand. Looking is not counted as opening it.
    pub(crate) async fn share_preview(
        &self,
        from: std::net::IpAddr,
        secret: &str,
        site: Option<&str>,
        languages: &str,
    ) -> Option<crate::pages::Preview> {
        let shares = self.shares.as_ref()?;
        let link = shares.open(from, secret).await.ok()?;
        let held = shares.contents(&link).await.ok()?;
        let first = held.items.first()?;
        let mut description = match held.kind {
            Kind::Item if first.video => "A video shared with you.".to_owned(),
            Kind::Item => "A picture shared with you.".to_owned(),
            Kind::Photos => wms_words::counted(
                "{count} picture or video shared with you.",
                "{count} pictures and videos shared with you.",
                held.items.len() as u64,
            ),
        };
        wms_words::Words::of(wms_words::chosen(self.core.ui_language(), languages)).put(&mut description);
        // The secret opened a link, so it holds nothing that needs escaping in an address.
        let image = site.filter(|_| first.picture).map(|site| format!("{site}{}", url_of(secret, first.id, "picture")));
        Some(crate::pages::Preview { title: held.title, description, image })
    }
}

/// Everything a shared video's stream is made from.
struct Convertible {
    files: Vec<MediaFile>,
    info: MediaInfo,
    plan: Plan,
    seconds: f64,
    rules: PlayRules,
    /// The hardware encoders the owner allows.
    encoders: String,
}

impl App {
    /// How a shared video is converted; None when it can't be.
    async fn convertible(&self, files: Vec<MediaFile>, item: i64) -> Result<Option<Convertible>, Problem> {
        let Some(first) = files.first() else { return Ok(None) };
        // A disc plays with its menus, in its module; there is no visitor's page for that.
        let by_module = self.library.item_modules(item).await.map_err(library_problem)?.play_route.is_some();
        if by_module || self.engine.get().is_none() || first.path.is_dir() {
            return Ok(None);
        }
        let mut length = 0;
        let mut first_info = None;
        for file in &files {
            // One that can't be read, or is protected, can't be converted. Why is not for a visitor.
            let Ok(info) = self.info_of(file).await else { return Ok(None) };
            if wms_guard::check(&file.path, Some(&info)).is_err() {
                return Ok(None);
            }
            let Some(ms) = info.duration_ms.filter(|ms| *ms > 0) else { return Ok(None) };
            length += ms;
            first_info.get_or_insert(info);
        }
        let Some(info) = first_info.filter(|info| info.video().is_some()) else { return Ok(None) };
        let settings = self.core.settings().await.map_err(problem)?;
        let rules = PlayRules::of(&settings);
        let request = PlanRequest {
            subtitle: SubtitleWish::Off,
            // Never the file itself: what it says about where it was made is left out of a stream.
            allow_direct: false,
            remote: true,
            limits: rules.limits,
            remote_limits: rules.remote_limits,
            file_parts: u32::try_from(files.len()).unwrap_or(1),
            audio_kbps: rules.audio_kbps,
            ..PlanRequest::default()
        };
        let plan = plan::plan(&info, &plan::web_browser(), &request);
        Ok(Some(Convertible {
            files,
            info,
            plan,
            seconds: length as f64 / 1000.0,
            rules,
            encoders: settings.hw_encoders,
        }))
    }

    /// A shared picture that only FFmpeg reads, such as a phone's HEIC. What can't be read isn't there.
    async fn foreign_picture(
        &self,
        shares: &Shares,
        source: PathBuf,
        width: Option<i64>,
        turn: u32,
    ) -> Result<PathBuf, Problem> {
        let engine = self.engine.get().ok_or_else(Problem::not_found)?;
        let _turn = self.shared_streams.picture_turn.acquire().await.map_err(|e| Problem::internal(&e))?;
        let folder = tempfile::Builder::new().prefix("shared-").tempdir().map_err(|e| Problem::internal(&e))?;
        let made = folder.path().join("picture.jpg");
        let options = run::RunOptions { timeout: Some(Duration::from_secs(60)), ..run::RunOptions::default() };
        let mut read = false;
        for way in wms_pictures::foreign_reads(&source, &made, wms_pictures::SHARED_MAX_WIDTH) {
            match run::run_checked(&engine.tools.ffmpeg, &run::args(&way), &options).await {
                Ok(_) => {
                    read = true;
                    break;
                }
                Err(error) => tracing::debug!(%error, "a shared picture can't be read this way"),
            }
        }
        if !read {
            return Err(Problem::not_found());
        }
        shares.picture_from(source, made, width, turn).await.map_err(share_problem)
    }

    /// The stream of a shared video, started when it isn't there. Everyone with the link shares it.
    async fn shared_stream(&self, caller: &Caller, secret: &str, item_id: &str) -> Result<Arc<Session>, Problem> {
        let (shares, link) = self.shared(caller, secret).await?;
        let item = number(item_id)?;
        let files = shares.files(&link, item).await.map_err(share_problem)?;
        let first = files.first().ok_or_else(Problem::not_found)?;
        let about = tokio::fs::metadata(&first.path).await.map_err(|_| Problem::not_found())?;
        let modified = about.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        // Another file in its place is another stream.
        let id = format!("clip-{}-{item}-{}-{modified}", link.id, about.len());
        let engine = self.engine()?;
        let gone = self.shared_streams.admit(&id, link.id, Instant::now()).ok_or_else(busy)?;
        shared_streams::stop(engine, gone).await;
        if let Some(session) = engine.sessions.get(&id) {
            return Ok(session);
        }
        let started = self.start_shared(engine, &id, item, files).await;
        if started.is_err() {
            shared_streams::stop(engine, self.shared_streams.take(&id)).await;
        }
        started
    }

    async fn start_shared(
        &self,
        engine: &crate::play::Engine,
        id: &str,
        item: i64,
        files: Vec<MediaFile>,
    ) -> Result<Arc<Session>, Problem> {
        let found = self.convertible(files, item).await?.ok_or_else(Problem::not_found)?;
        let (input, list) = self.stream_input(engine, id, &found.files, &found.info).await?;
        if let Some(list) = list {
            self.shared_streams.keep_list(id, list);
        }
        let picture = found.info.video();
        let transfer = picture.and_then(|v| v.video.as_ref()).and_then(|v| v.color_transfer.as_deref());
        let range = if transfer == Some("arib-std-b67") { HdrRange::Hlg } else { HdrRange::Pq };
        let mut spec = Spec::from_plan(id, input, found.seconds, &found.plan, range);
        found.rules.apply(&mut spec);
        spec.quality.hw = allowed_hardware(&found.encoders, &engine.hardware);
        spec.item_id = item;
        if let Some(stream) = picture {
            spec.video_codec.clone_from(&stream.codec);
            if let Some(facts) = &stream.video {
                spec.sized_as(facts);
            }
        }
        if !spec.copy_video {
            let facts = found.info.video().and_then(|v| v.video.as_ref());
            spec.video_filter = facts.and_then(|f| picture_filter(f, false));
        }
        engine.sessions.cap_for_machine(&mut spec);
        engine.sessions.ensure(spec).await.map_err(hls_problem)
    }
}

/// An answer no search engine lists.
fn unlisted(mut response: Response) -> Response {
    response.headers_mut().insert(HeaderName::from_static("x-robots-tag"), HeaderValue::from_static("noindex"));
    response
}

impl ShareApi for App {
    async fn list_shares(&self, caller: Caller, query: ListSharesQuery) -> Outcome<ShareList> {
        let all = query.all.unwrap_or(false);
        let links = self.share_links()?.list(caller.viewer()?, all).await.map_err(share_problem)?;
        Ok(ShareList { shares: links.into_iter().map(share).collect() }.into())
    }

    async fn create_share(&self, caller: Caller, body: NewShare) -> Outcome<ShareMade> {
        let items = body.item_ids.iter().map(|id| number(id)).collect::<Result<_, _>>()?;
        let draft = Draft {
            kind: match body.kind {
                ShareKind::Photos => Kind::Photos,
                // The contract's checks have refused `Unknown` already.
                ShareKind::Item | ShareKind::Unknown => Kind::Item,
            },
            items,
            title: body.title,
            days: body.days.into(),
            allow_download: body.allow_download,
        };
        let made = self.share_links()?.create(caller.viewer()?, draft).await.map_err(share_problem)?;
        Ok(ShareMade { secret: made.secret.into(), share: share(made.link) }.into())
    }

    async fn end_share(&self, caller: Caller, share_id: String) -> Outcome<()> {
        let id = number(&share_id)?;
        self.share_links()?.end(caller.viewer()?, id).await.map_err(share_problem)?;
        if let Some(engine) = self.engine.get() {
            shared_streams::stop(engine, self.shared_streams.take_link(id)).await;
        }
        Ok(().into())
    }

    async fn open_share(&self, caller: Caller, secret: String) -> Outcome<SharedLink> {
        let (shares, link) = self.shared(&caller, &secret).await?;
        let held = shares.contents(&link).await.map_err(share_problem)?;
        shares.count(&link).await.map_err(share_problem)?;
        let items = held
            .items
            .into_iter()
            .map(|item| SharedItem {
                id: item.id.to_string(),
                kind: if item.video { SharedItemKind::Video } else { SharedItemKind::Picture },
                title: item.title,
                picture: item.picture.then(|| url_of(&secret, item.id, "picture")),
                original: (held.allow_download && !item.video).then(|| url_of(&secret, item.id, "original")),
                playback: item.video.then(|| url_of(&secret, item.id, "playback")),
            })
            .collect();
        Ok(SharedLink {
            kind: kind_of(held.kind),
            title: held.title,
            allow_download: held.allow_download,
            expires_at: held.expires_at.map(when),
            items,
        }
        .into())
    }

    async fn get_calendar(&self, caller: Caller, file: String) -> Outcome<Response> {
        self.core.link_try(caller.origin.address).map_err(problem)?;
        let secret = file.strip_suffix(".ics").unwrap_or(&file);
        let calendar = match self.library.calendar(secret).await {
            Err(wms_library::Error::NotFound) => {
                self.core.link_miss(caller.origin.address).map_err(problem)?;
                return Err(Problem::not_found());
            }
            other => other.map_err(library_problem)?,
        };
        let kind = HeaderValue::from_static("text/calendar; charset=utf-8");
        let keep = HeaderValue::from_static("private, no-cache");
        Ok(([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, keep)], calendar).into_response().into())
    }

    async fn get_shared_picture(
        &self,
        caller: Caller,
        secret: String,
        item_id: String,
        query: GetSharedPictureQuery,
    ) -> Outcome<Response> {
        let (shares, link) = self.shared(&caller, &secret).await?;
        let width = query.w.map(i64::from);
        let path = match shares.picture(&link, number(&item_id)?, width).await {
            Err(wms_share::Error::Foreign(source, turn)) => self.foreign_picture(shares, source, width, turn).await?,
            made => made.map_err(share_problem)?,
        };
        let size = std::fs::metadata(&path).map_err(|_| Problem::not_found())?.len();
        file(path, size, caller.range.as_deref(), "image/jpeg")
    }

    async fn get_shared_original(&self, caller: Caller, secret: String, item_id: String) -> Outcome<Response> {
        let (shares, link) = self.shared(&caller, &secret).await?;
        let original = shares.original(&link, number(&item_id)?).await.map_err(share_problem)?;
        let answer = file(original.path, original.size, caller.range.as_deref(), original.content_type)?;
        let name = HeaderValue::from_str(&format!("attachment; filename=\"{}\"", original.file_name))
            .map_err(|e| Problem::internal(&e))?;
        Ok(answer.header(header::CONTENT_DISPOSITION, name))
    }

    async fn get_shared_playback(&self, caller: Caller, secret: String, item_id: String) -> Outcome<SharedPlayback> {
        let (shares, link) = self.shared(&caller, &secret).await?;
        let id = number(&item_id)?;
        let ready = |state, what| SharedPlayback { state, url: Some(url_of(&secret, id, what)), message: None };
        if self.shared_clip(shares, &link, id).await?.is_some() {
            return Ok(ready(SharedPlaybackState::File, "video").into());
        }
        let files = shares.files(&link, id).await.map_err(share_problem)?;
        if self.convertible(files, id).await?.is_some() {
            return Ok(ready(SharedPlaybackState::Stream, "hls/playlist.m3u8").into());
        }
        let message = Some(UNPLAYABLE.into());
        Ok(SharedPlayback { state: SharedPlaybackState::Unavailable, url: None, message }.into())
    }

    async fn get_shared_video(&self, caller: Caller, secret: String, item_id: String) -> Outcome<Response> {
        let (shares, link) = self.shared(&caller, &secret).await?;
        let clip = self.shared_clip(shares, &link, number(&item_id)?).await?.ok_or_else(Problem::not_found)?;
        file(clip.path, clip.size, caller.range.as_deref(), clip.content_type)
    }

    async fn get_shared_playlist(&self, caller: Caller, secret: String, item_id: String) -> Outcome<Response> {
        let session = self.shared_stream(&caller, &secret, &item_id).await?;
        let piece = |n: u32| format!("segments/{n}{}", wms_play::hls::SEGMENT_EXT);
        Ok(unlisted(text_answer(HLS_TYPE, session.playlist("segments/init.mp4", piece))).into())
    }

    async fn get_shared_segment(
        &self,
        caller: Caller,
        secret: String,
        item_id: String,
        segment: String,
    ) -> Outcome<Response> {
        let session = self.shared_stream(&caller, &secret, &item_id).await?;
        let made = if segment == "init.mp4" {
            session.warm().await;
            session.init_segment().await
        } else {
            let n = segment.strip_suffix(wms_play::hls::SEGMENT_EXT).and_then(|n| n.parse().ok());
            session.segment(n.ok_or_else(Problem::not_found)?).await
        };
        let mut response = ranged::serve(&made.map_err(hls_problem)?, "video/mp4", caller.range(), None, None).await?;
        response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        Ok(unlisted(response).into())
    }
}
