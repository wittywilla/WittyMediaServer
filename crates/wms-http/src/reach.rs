// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The page an outside test visits. It isn't part of the client API: it's for a person's phone, not for an app.

use axum::{
    extract::Request,
    response::{IntoResponse, Response},
};
use http::header;
use wms_api::Problem;
use wms_remote::service::Reached;

use crate::{App, Peer, Secure, api, origin_of};

/// Everything the page shows: nothing about the server.
fn page(heading: &str, words: &str) -> Response {
    let html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Connection test</title>\
         <style>body{{margin:0;min-height:100vh;display:grid;place-items:center;padding:24px;box-sizing:border-box;font:18px/1.5 system-ui,sans-serif;background:#0f1115;color:#e8eaf0}}main{{max-width:32em}}h1{{font-size:1.5em;margin:0 0 .4em}}</style>\
         </head><body><main role=\"main\"><h1>{heading}</h1><p>{words}</p></main></body></html>"
    );
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'"),
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        ],
        html,
    )
        .into_response()
}

/// `GET /api/v2/reach/{nonce}`, for anyone. An address that isn't a test's, or that has run out, looks like any other
/// missing page.
pub(crate) async fn answer(app: App, nonce: String, request: Request) -> Response {
    let Some(remote) = app.remote.as_ref() else { return Problem::not_found().into_response() };
    let Some(Peer(peer)) = request.extensions().get::<Peer>().copied() else {
        return Problem::not_found().into_response();
    };
    let origin = origin_of(peer, request.headers());
    let via = if request.extensions().get::<Secure>().is_some() { "https" } else { "http" };
    match remote.reached(&nonce, api::remote::place_of(&origin), via, &origin.address.to_string()).await {
        Reached::Unknown => Problem::not_found().into_response(),
        Reached::SelfCheck => page("OK", "self-check"),
        Reached::Away => page(
            "It works!",
            "Your server answered from outside your home. You can close this page and go back to Settings.",
        ),
        Reached::Home => page(
            "This device is at home",
            "Your server answered, but this device is on your home network, so that proves nothing yet. Turn off Wi-Fi on your phone so it uses mobile data, and open this address again.",
        ),
    }
}
