// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server asks of the internet for the library's routes: the logo service's HTTP.

use std::{path::PathBuf, sync::Arc, time::Duration};

use wms_library::{Library, LogoRows};
use wms_metadata::{Fetch, FetchError, HttpFetch, Request};
use wms_pictures::logos::{
    HttpReply, HttpRequest, LogoDir, Logos, SystemClock, Transport, TransportError, WikimediaSource,
};

/// How long one ask of a logo source may take.
const TIMEOUT: Duration = Duration::from_secs(20);

/// The logo service, as the server runs it.
pub(crate) type LogoService = Logos<LogoRows, WikimediaSource<Internet, SystemClock>, SystemClock>;

/// HTTP to a logo source, through the same guarded client the metadata services use: it connects only to addresses on
/// the internet (never this computer or the home network, even when a name leads there), follows a
/// few redirects (https only) and looks at each one, speaks only `http` and `https`, and gives up after 20 seconds.
#[derive(Clone)]
pub(crate) struct Internet {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Internet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Internet")
    }
}

enum Inner {
    Real(Result<HttpFetch, String>),
    Fake(Fake),
}

/// An answer for each ask, instead of the internet, for tests.
pub type Fake = Arc<dyn Fn(&HttpRequest) -> Result<HttpReply, TransportError> + Send + Sync>;

impl Internet {
    pub(crate) fn new() -> Internet {
        Internet { inner: Arc::new(Inner::Real(HttpFetch::new("WittyMediaServer").map_err(|e| e.to_string()))) }
    }

    pub(crate) fn fake(answer: Fake) -> Internet {
        Internet { inner: Arc::new(Inner::Fake(answer)) }
    }
}

impl Transport for Internet {
    async fn get(&self, request: HttpRequest) -> Result<HttpReply, TransportError> {
        let fetch = match &*self.inner {
            Inner::Fake(answer) => return answer(&request),
            Inner::Real(fetch) => fetch.as_ref().map_err(|e| TransportError(e.clone()))?,
        };
        let asked = Request::get(request.url)
            .header("User-Agent", request.user_agent)
            .timeout(TIMEOUT)
            .limits(wms_metadata::limits::PICTURE)
            .max_bytes(request.max_bytes);
        match fetch.fetch(asked).await {
            Ok(reply) => Ok(HttpReply { status: reply.status, body: reply.body }),
            Err(FetchError::TooBig) => Err(TransportError("the answer is too big".into())),
            Err(e) => Err(TransportError(e.to_string())),
        }
    }
}

/// The logo service over the library's rows, keeping pictures in `dir`. Starts its background work.
pub(crate) fn logos(library: &Library, dir: PathBuf, internet: Internet) -> Arc<LogoService> {
    let source = WikimediaSource::new(internet, SystemClock);
    let service = Logos::new(library.logo_rows(), LogoDir::new(dir), source, SystemClock, Duration::from_secs(1));
    service.at_start();
    service
}

/// HTTP to a transcode manager the owner named: the one place the server reaches into a private network on purpose. It
/// never follows a redirect, takes at most 16 MB of answer and gives up after 15 seconds.
pub(crate) struct ManagerNet(Result<HttpFetch, String>);

impl ManagerNet {
    pub(crate) fn new() -> ManagerNet {
        ManagerNet(HttpFetch::new("WittyMediaServer").map_err(|e| e.to_string()))
    }
}

impl wms_play::convert::manager::Transport for ManagerNet {
    fn send(
        &self,
        req: wms_play::convert::manager::HttpRequest,
    ) -> wms_play::convert::manager::BoxFuture<'_, Result<wms_play::convert::manager::HttpResponse, ()>> {
        use wms_play::convert::manager::{MAX_ANSWER, Method, REQUEST_TIMEOUT};
        Box::pin(async move {
            let fetch = self.0.as_ref().map_err(|_| ())?;
            let mut asked = match (req.method, req.body) {
                (Method::Post, body) => {
                    Request::post_json(req.url, String::from_utf8(body.unwrap_or_default()).map_err(|_| ())?)
                }
                (Method::Get, _) => Request::get(req.url),
            };
            for (k, v) in req.headers {
                if !k.eq_ignore_ascii_case("content-type") {
                    asked = asked.header(&k, &v);
                }
            }
            asked.trusted_host = true;
            asked.follow_redirects = false;
            let asked = asked.timeout(REQUEST_TIMEOUT).max_bytes(MAX_ANSWER);
            let reply = fetch.fetch(asked).await.map_err(|_| ())?;
            Ok(wms_play::convert::manager::HttpResponse { status: reply.status, body: reply.body })
        })
    }
}
