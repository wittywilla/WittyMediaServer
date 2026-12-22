// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What changed on a page since the render an app has.

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use serde_json::{Value, json};
use witty_client_api::types::{DiffRenderedScreenQuery, ScreenRequest};
use wms_api::server::ScreenDiffApi;
use wms_api::{Outcome, Problem};

use crate::api::screens::{ask, json_answer, screen_problem};
use crate::{App, Caller};

impl ScreenDiffApi for App {
    async fn diff_rendered_screen(
        &self,
        caller: Caller,
        screen_id: String,
        query: DiffRenderedScreenQuery,
        body: ScreenRequest,
    ) -> Outcome<Response> {
        let account = caller.viewer()?.account.id;
        let page = self.screens.page(ask(&caller, body)?, &screen_id).await.map_err(screen_problem)?;
        let tag = HeaderValue::from_str(&page.etag).map_err(|e| Problem::internal(&e))?;
        if query.since == page.etag {
            let private = HeaderValue::from_static("private, no-cache");
            let headers = [(header::CACHE_CONTROL, private), (header::ETAG, tag)];
            return Ok((StatusCode::NOT_MODIFIED, headers).into_response().into());
        }
        let had = self.renders.get(account, &query.since);
        self.renders.keep(account, &page.etag, &page.json);
        let read = |json: &[u8]| serde_json::from_slice::<witty_screens::Document>(json).ok();
        let patches = had.and_then(|old| Some(witty_screens::diff(&read(&old)?, &read(&page.json)?)));
        let answer = match patches {
            Some(patches) => json!({"etag": page.etag, "patches": patches}),
            None => {
                let document: Value = serde_json::from_slice(&page.json).map_err(|e| Problem::internal(&e))?;
                json!({"etag": page.etag, "document": document})
            }
        };
        let mut response = json_answer(&answer)?;
        response.headers_mut().insert(header::ETAG, tag);
        response.headers_mut().insert(header::CONTENT_LANGUAGE, HeaderValue::from_static(page.language));
        Ok(response.into())
    }
}
