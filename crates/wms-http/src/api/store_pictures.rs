// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A store module's icon and screenshots, by way of the server. The rules are in `wms_modules`.

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, header};
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::StorePicturesApi};

use super::modules::trouble;
use crate::{App, Caller};

impl StorePicturesApi for App {
    async fn get_store_picture(
        &self,
        _: Caller,
        module_id: String,
        index: String,
        query: GetStorePictureQuery,
    ) -> Outcome<Response> {
        let number: usize = index.parse().map_err(|_| Problem::not_found())?;
        let modules = self.running_modules()?;
        let (kind, bytes) =
            modules.store_picture(&module_id, number, query.store.as_deref()).await.map_err(trouble)?;
        let mut answer = bytes.into_response();
        let headers = answer.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
        Ok(answer.into())
    }
}
