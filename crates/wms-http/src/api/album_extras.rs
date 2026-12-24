// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What lies beside an album: booklets, notes and scans, each with a signed address, as a page's pictures and frames send
//! no header.

use std::time::Duration;

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, header};
use witty_client_api::types::*;
use wms_api::{Outcome, server::AlbumExtrasApi};
use wms_library::{AlbumExtraOpened, ExtraOpened};

use super::{
    library_problem,
    music_browse::{booklet, extra_kind, picture},
    number, problem,
};
use crate::{App, Caller};

/// How long an address works.
const LASTS: Duration = Duration::from_secs(3600);

fn path(album: i64) -> String {
    format!("{}/music/albums/{album}/extras/file", witty_client_api::BASE_PATH)
}

impl AlbumExtrasApi for App {
    async fn list_album_extras(&self, caller: Caller, album_id: String) -> Outcome<AlbumExtraList> {
        let (viewer, album) = (caller.viewer()?, number(&album_id)?);
        let found = self.library.album_extras(viewer, album).await.map_err(library_problem)?;
        let path = path(album);
        let signed = self.core.sign_address(&path, viewer.account.id, LASTS);
        let files = found
            .into_iter()
            .map(|e| {
                let name: String = url::form_urlencoded::byte_serialize(e.name.as_bytes()).collect();
                AlbumExtra {
                    url: format!("{path}?name={name}&{signed}"),
                    name: e.name,
                    kind: extra_kind(e.kind),
                    size: i64::try_from(e.size).unwrap_or(i64::MAX),
                }
            })
            .collect();
        Ok(AlbumExtraList { files }.into())
    }

    async fn get_album_extra(&self, caller: Caller, album_id: String, query: GetAlbumExtraQuery) -> Outcome<Response> {
        // Not signed in: the address is what says who is asking, and for how long.
        let album = number(&album_id)?;
        let signed = format!("a={}&exp={}&sig={}", query.a, query.exp, query.sig);
        let viewer = self.core.address_viewer(&path(album), &signed).await.map_err(problem)?;
        let opened = self.library.open_album_extra(&viewer, album, query.name).await.map_err(library_problem)?;
        let mut answer = match opened {
            AlbumExtraOpened::Picture(found) => picture(&caller, found),
            // It sets its own rules, so that a browser's PDF viewer can show it.
            AlbumExtraOpened::Read(ExtraOpened::Pdf(file, size)) => return Ok(booklet(file, size)?.into()),
            AlbumExtraOpened::Read(ExtraOpened::Text(text)) => {
                let kind = HeaderValue::from_static("text/plain; charset=utf-8");
                let keep = HeaderValue::from_static("private, no-cache");
                ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, keep)], text).into_response()
            }
        };
        let headers = answer.headers_mut();
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
        Ok(answer.into())
    }
}
