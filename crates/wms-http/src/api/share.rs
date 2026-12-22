// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Share links: making and ending them, and what a visitor with a link's secret gets.

use std::path::{Path, PathBuf};

use axum::response::Response;
use http::{HeaderName, HeaderValue, header};
use wms_api::{Outcome, Problem, server::ShareApi};
use wms_share::{Draft, Kind, Link, Opened, Shares};

use super::offline::send_range;
use super::*;
use crate::{App, Caller};

/// What a visitor is told about a video that can't be played from a link. It doesn't say why.
const UNPLAYABLE: &str = "This video can't be played from a share link.";

/// An error from the share rules, as the contract says it.
fn share_problem(error: wms_share::Error) -> Problem {
    match error {
        wms_share::Error::NotFound => Problem::not_found(),
        wms_share::Error::Core(error) => problem(error),
        wms_share::Error::Library(error) => library_problem(error),
        wms_share::Error::Invalid { field, message } => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right").detail(message).field(field)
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

fn share(link: Link) -> Share {
    Share {
        id: link.id.to_string(),
        kind: kind_of(link.kind),
        title: link.title,
        items: i32::try_from(link.items).unwrap_or(i32::MAX),
        allow_download: link.allow_download,
        created_at: when(link.created_at),
        expires_at: link.expires_at.map(when),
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
    fn share_links(&self) -> Result<&Shares, Problem> {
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
        self.share_links()?.end(caller.viewer()?, number(&share_id)?).await.map_err(share_problem)?;
        Ok(().into())
    }

    async fn open_share(&self, caller: Caller, secret: String) -> Outcome<SharedLink> {
        let (shares, link) = self.shared(&caller, &secret).await?;
        let held = shares.contents(&link).await.map_err(share_problem)?;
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

    async fn get_shared_picture(
        &self,
        caller: Caller,
        secret: String,
        item_id: String,
        query: GetSharedPictureQuery,
    ) -> Outcome<Response> {
        let (shares, link) = self.shared(&caller, &secret).await?;
        let path = shares.picture(&link, number(&item_id)?, query.w.map(i64::from)).await.map_err(share_problem)?;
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
        Ok(match self.shared_clip(shares, &link, id).await? {
            Some(_) => SharedPlayback {
                state: SharedPlaybackState::File,
                url: Some(url_of(&secret, id, "video")),
                message: None,
            },
            None => {
                SharedPlayback { state: SharedPlaybackState::Unavailable, url: None, message: Some(UNPLAYABLE.into()) }
            }
        }
        .into())
    }

    async fn get_shared_video(&self, caller: Caller, secret: String, item_id: String) -> Outcome<Response> {
        let (shares, link) = self.shared(&caller, &secret).await?;
        let clip = self.shared_clip(shares, &link, number(&item_id)?).await?.ok_or_else(Problem::not_found)?;
        file(clip.path, clip.size, caller.range.as_deref(), clip.content_type)
    }
}
