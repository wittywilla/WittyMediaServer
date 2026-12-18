// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server asks of the internet for the library's routes: the logo service's HTTP.

use std::{path::PathBuf, sync::Arc, time::Duration};

use wms_library::{Library, LogoRows};
use wms_metadata::{Fetch, FetchError, HttpFetch, Request};
use wms_pictures::logos::{
    HttpReply, HttpRequest, LogoDir, Logos, SystemClock, Transport, TransportError, WikimediaSource,
};

/// How many redirects a logo's address may lead through. Every one is checked like the first address.
const REDIRECTS: usize = 3;

/// How long one ask of a logo source may take.
const TIMEOUT: Duration = Duration::from_secs(20);

/// The logo service, as the server runs it.
pub(crate) type LogoService = Logos<LogoRows, WikimediaSource<Internet, SystemClock>, SystemClock>;

/// HTTP to a logo source, through the same guarded client the metadata services use: it connects only to addresses on
/// the internet (never this computer or the home network, even when a name leads there), follows at most
/// [`REDIRECTS`] redirects and looks at each one, speaks only `http` and `https`, and gives up after 20 seconds.
pub(crate) struct Internet {
    fetch: Result<HttpFetch, String>,
}

impl Internet {
    pub(crate) fn new() -> Internet {
        Internet { fetch: HttpFetch::new("WittyMediaServer").map_err(|e| e.to_string()) }
    }
}

impl Transport for Internet {
    async fn get(&self, request: HttpRequest) -> Result<HttpReply, TransportError> {
        let fetch = self.fetch.as_ref().map_err(|e| TransportError(e.clone()))?;
        let asked = Request::get(request.url)
            .header("User-Agent", request.user_agent)
            .timeout(TIMEOUT)
            .max_bytes(request.max_bytes)
            .max_redirects(REDIRECTS);
        match fetch.fetch(asked).await {
            Ok(reply) => Ok(HttpReply { status: reply.status, body: reply.body }),
            Err(FetchError::TooBig) => Err(TransportError("the answer is too big".into())),
            Err(e) => Err(TransportError(e.to_string())),
        }
    }
}

/// The logo service over the library's rows, keeping pictures in `dir`. Starts its background work.
pub(crate) fn logos(library: &Library, dir: PathBuf) -> Arc<LogoService> {
    let source = WikimediaSource::new(Internet::new(), SystemClock);
    let service = Logos::new(library.logo_rows(), LogoDir::new(dir), source, SystemClock, Duration::from_secs(1));
    service.at_start();
    service
}
