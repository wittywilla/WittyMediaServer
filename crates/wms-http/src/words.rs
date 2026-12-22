// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What went wrong, in the language of whoever asked.
//!
//! An error is made in many places, and none of them knows who asks. So it is made in English, and on its way out what
//! a person reads of it is said again: its title, its detail, what to do about it, and what is wrong with each field.
//! Its code and the names of its fields are for programs and stay as they are.

use axum::{
    extract::{Request, State},
    middleware::Next,
    response::{IntoResponse, Response},
};
use http::{HeaderValue, header};
use wms_api::Written;
use wms_core::Core;
use wms_words::{Words, chosen};

/// Says the errors the API answers with in the server's language, or when it is set to none, in the one asked for.
pub(crate) async fn problems(State(core): State<Core>, request: Request, next: Next) -> Response {
    let asked = request.headers().get(header::ACCEPT_LANGUAGE).cloned();
    let mut response = next.run(request).await.into_response();
    let Some(Written(mut problem)) = response.extensions_mut().remove::<Written>() else { return response };
    let words = Words::of(chosen(core.ui_language(), asked.as_ref().and_then(|v| v.to_str().ok()).unwrap_or_default()));
    let was = problem.clone();
    words.put(&mut problem.title);
    problem.detail.iter_mut().chain(problem.fix.iter_mut()).for_each(|s| words.put(s));
    problem.errors.iter_mut().flatten().for_each(|e| words.put(&mut e.detail));
    if problem != was
        && let Ok(json) = serde_json::to_vec(&problem)
    {
        response.headers_mut().remove(header::CONTENT_LENGTH);
        *response.body_mut() = json.into();
    }
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_LANGUAGE, HeaderValue::from_static(words.language()));
    headers.append(header::VARY, HeaderValue::from_static("accept-language"));
    response
}
