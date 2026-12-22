// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The id every answer carries in `X-Request-Id`, and everything the server says to its log meanwhile with it.

use axum::{extract::Request, middleware::Next, response::Response};
use http::{HeaderName, HeaderValue};
use wms_log::request::{RequestId, within};

const NAME: HeaderName = HeaderName::from_static("x-request-id");

/// Handles a request under its id: the one it came with when that is a plain one, else a new one.
pub(crate) async fn around(request: Request, next: Next) -> Response {
    let given = request.headers().get(&NAME).and_then(|v| Some((RequestId::given(v.as_bytes())?, v.clone())));
    let (id, value) = match given {
        Some((id, value)) => (id, Some(value)),
        None => {
            let id = RequestId::fresh();
            (id, HeaderValue::from_str(id.as_str()).ok())
        }
    };
    let mut response = within(id, crate::every_answer(request, next)).await;
    if let Some(value) = value {
        response.headers_mut().insert(NAME, value);
    }
    response
}
