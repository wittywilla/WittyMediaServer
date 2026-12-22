// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A live stream over HTTP is read by FFmpeg, and left to itself FFmpeg asks for the key of an
//! encrypted HLS playlist the moment it sees one: no option of its HLS demuxer turns that off. It
//! also makes its own connections, so it would go wherever a playlist or a redirect sends it.
//!
//! So FFmpeg is pointed at this gate instead, a small server on this machine's loopback address, for
//! that one stream. Every playlist FFmpeg reads has been read here first and written out again, naming
//! only addresses of the gate: a key is refused before FFmpeg sees it, and a playlist can't lead FFmpeg
//! anywhere else. FFmpeg's command line no longer holds the stream's address either, which can hold a
//! login.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use futures_util::stream;
use http::{HeaderMap, HeaderName, HeaderValue, Method, Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Empty, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::TcpListener;
use tokio::sync::watch;
use url::Url;

use crate::picture::{self, Pictures};
use crate::addr::Reach;
use crate::error::GateError;
use crate::guard::{SCRAMBLED_REASON, head_is_scrambled};
use crate::hls::{
    HlsAttr, hls_key_protection, keeps_tag, looks_like_hls, looks_like_manifest, parse_hls_attrs, strip_bom,
};
use crate::names::{Address, Kind, Names};
use crate::upstream::{Body, NetClient, Upstream, UpstreamError, UpstreamRequest};

/// More than any real live playlist.
pub const MAX_GATE_PLAYLIST: usize = 2 << 20;
/// How much of a segment is looked at before any of it is passed on.
pub const GATE_SNIFF: usize = 32 << 10;

/// How long the stream's server has to answer a request as far as the gate reads it: its headers, the start of what it
/// sends, and the whole of a playlist. A playlist that trickles in, or never ends, is given up.
const ANSWER_TIME: Duration = Duration::from_secs(45);
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_HEADER_BYTES: usize = 16 << 10;

/// Called once, with why, when the gate refuses its stream.
pub type Refuse = Arc<dyn Fn(&str) + Send + Sync>;

/// What a gate is started with.
pub struct GateOptions {
    home: bool,
    refuse: Refuse,
    changed: Option<Changed>,
    upstream: Option<Arc<dyn Upstream>>,
    answer_time: Duration,
}

impl GateOptions {
    /// `home` says the stream was named by the owner or a playlist on the home network, so it may
    /// lead to the home network; anything else stays on the internet. `refuse` hears why a stream is
    /// refused.
    pub fn new(home: bool, refuse: impl Fn(&str) + Send + Sync + 'static) -> GateOptions {
        GateOptions { home, refuse: Arc::new(refuse), changed: None, upstream: None, answer_time: ANSWER_TIME }
    }

    /// Hears that the picture's codec changed, so that whatever reads the stream can start over.
    #[must_use]
    pub fn changed(mut self, changed: impl Fn() + Send + Sync + 'static) -> GateOptions {
        self.changed = Some(Arc::new(changed));
        self
    }

    /// Gives the stream's server this long to answer, rather than the usual time.
    #[cfg(test)]
    pub(crate) fn answer_time(mut self, time: Duration) -> GateOptions {
        self.answer_time = time;
        self
    }

    /// Reaches the stream's server some other way than the checked client of its [`Reach`].
    #[must_use]
    pub fn upstream(mut self, upstream: Arc<dyn Upstream>) -> GateOptions {
        self.upstream = Some(upstream);
        self
    }
}

/// Hears that the picture's codec changed.
type Changed = Arc<dyn Fn() + Send + Sync>;

/// What reading a playlist came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rewrite {
    /// The playlist FFmpeg may see.
    Allowed(Vec<u8>),
    /// Why the stream may not be played.
    Refused(&'static str),
}

pub(crate) struct Shared {
    pub upstream: Arc<dyn Upstream>,
    pub ua: String,
    pub headers: HeaderMap,
    pub refuse: Refuse,
    pub refused: AtomicBool,
    pub local: SocketAddr,
    pub secret: String,
    pub entry: String,
    pub answer_time: Duration,
    pub names: Mutex<Names>,
    changed: Option<Changed>,
    pictures: Mutex<Pictures>,
}

/// A gate for one stream. Dropping it ends it.
pub struct HlsGate {
    pub(crate) shared: Arc<Shared>,
    shutdown: watch::Sender<bool>,
}

impl Drop for HlsGate {
    fn drop(&mut self) {
        self.close();
    }
}

impl HlsGate {
    /// Starts a gate for the stream at `addr`. `input` is FFmpeg's input options for it: the user
    /// agent and headers in them are kept here, to be sent to the stream's server.
    pub async fn start(addr: &str, input: &[String], options: GateOptions) -> Result<HlsGate, GateError> {
        let listener = TcpListener::bind("127.0.0.1:0").await.map_err(GateError::Listen)?;
        let local = listener.local_addr().map_err(GateError::Listen)?;
        let mut ua = String::new();
        let mut headers = HeaderMap::new();
        for pair in input.windows(2) {
            match pair[0].as_str() {
                "-user_agent" => ua.clone_from(&pair[1]),
                "-headers" => headers = parse_ffmpeg_headers(&pair[1]),
                _ => {}
            }
        }
        let reach = if options.home { Reach::Home } else { Reach::Internet };
        let mut names = Names::default();
        let entry = names.name(addr, Kind::Entry);
        let shared = Arc::new(Shared {
            answer_time: options.answer_time,
            upstream: options.upstream.unwrap_or_else(|| Arc::new(NetClient::new(reach))),
            ua,
            headers,
            refuse: options.refuse,
            refused: AtomicBool::new(false),
            local,
            secret: secret().map_err(GateError::Listen)?,
            entry,
            names: Mutex::new(names),
            changed: options.changed,
            pictures: Mutex::default(),
        });
        let (shutdown, rx) = watch::channel(false);
        tokio::spawn(accept(listener, shared.clone(), rx));
        Ok(HlsGate { shared, shutdown })
    }

    /// Ends the gate, and any request still going through it.
    pub fn close(&self) {
        let _ = self.shutdown.send(true);
    }

    /// FFmpeg's input options with the gate in place of the stream: it needs nothing but plain HTTP to
    /// this machine, and what the stream's server wants to see stays here.
    pub fn args(&self, input: &[String]) -> Vec<String> {
        let mut out = Vec::with_capacity(input.len());
        let mut i = 0;
        while i < input.len() {
            let a = &input[i];
            let has_value = i + 1 < input.len();
            match a.as_str() {
                "-user_agent" | "-headers" if has_value => i += 1,
                "-protocol_whitelist" if has_value => {
                    out.push(a.clone());
                    out.push("http,tcp".to_owned());
                    i += 1;
                }
                "-i" if has_value => {
                    out.push(a.clone());
                    out.push(self.entry_url());
                    i += 1;
                }
                _ => out.push(a.clone()),
            }
            i += 1;
        }
        out
    }

    /// The gate's address for a name.
    pub fn url(&self, name: &str) -> String {
        self.shared.url(name)
    }

    /// The gate's address for the stream itself: what FFmpeg is given to open.
    pub fn entry_url(&self) -> String {
        self.shared.url(&self.shared.entry)
    }

    /// Where the gate listens: this machine's loopback address.
    pub fn local_addr(&self) -> SocketAddr {
        self.shared.local
    }

    /// Whether the stream has been refused.
    pub fn is_refused(&self) -> bool {
        self.shared.refused.load(Ordering::SeqCst)
    }

    /// Reads a playlist and gives back the playlist FFmpeg may see, or why the stream may not be
    /// played. `base` is where the playlist came from.
    pub fn rewrite(&self, base: &Url, playlist: &[u8]) -> Result<Rewrite, GateError> {
        self.shared.rewrite(base, playlist)
    }
}

/// Sixteen random bytes, written in base 32.
fn secret() -> io::Result<String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|_| io::Error::other("no randomness to make a secret from"))?;
    Ok(data_encoding::BASE32_NOPAD.encode(&b))
}

/// Reads FFmpeg's `-headers` text: one `Name: value` to a line.
pub fn parse_ffmpeg_headers(s: &str) -> HeaderMap {
    let mut h = HeaderMap::new();
    for l in s.split_inclusive('\n') {
        let Some((k, v)) = l.trim().split_once(':') else { continue };
        let k = k.trim();
        if k.is_empty() {
            continue;
        }
        if let (Ok(k), Ok(v)) = (HeaderName::from_bytes(k.as_bytes()), HeaderValue::from_str(v.trim())) {
            h.append(k, v);
        }
    }
    h
}

/// Headers that belong to a connection, not to a request: whatever `-headers` held of these, the
/// client chooses for itself.
fn is_connection_header(k: &HeaderName) -> bool {
    [
        header::HOST,
        header::CONTENT_LENGTH,
        header::TRANSFER_ENCODING,
        header::CONNECTION,
        header::UPGRADE,
        header::TE,
        header::TRAILER,
        header::PROXY_AUTHORIZATION,
    ]
    .contains(k)
}

/// Finishes once the gate is closed (or gone).
async fn stopped(rx: &mut watch::Receiver<bool>) {
    loop {
        if *rx.borrow_and_update() || rx.changed().await.is_err() {
            return;
        }
    }
}

async fn accept(listener: TcpListener, shared: Arc<Shared>, stop: watch::Receiver<bool>) {
    let mut watcher = stop.clone();
    loop {
        tokio::select! {
            _ = stopped(&mut watcher) => return,
            got = listener.accept() => {
                let Ok((stream, _)) = got else {
                    // Out of connections or the like: wait a moment rather than spin.
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                let shared = shared.clone();
                let mut stop = stop.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |req| {
                        let shared = shared.clone();
                        async move { Ok::<_, Infallible>(shared.serve(req).await) }
                    });
                    let conn = http1::Builder::new()
                        .timer(TokioTimer::new())
                        .header_read_timeout(HEADER_READ_TIMEOUT)
                        .max_buf_size(MAX_HEADER_BYTES)
                        .serve_connection(TokioIo::new(stream), service);
                    tokio::select! {
                        _ = conn => {}
                        _ = stopped(&mut stop) => {}
                    }
                });
            }
        }
    }
}

fn empty(status: StatusCode) -> Response<Body> {
    let mut r = Response::new(Empty::new().map_err(|never| match never {}).boxed_unsync());
    *r.status_mut() = status;
    r
}

fn full(status: StatusCode, content: Vec<u8>) -> Response<Body> {
    let mut r =
        Response::new(http_body_util::Full::new(Bytes::from(content)).map_err(|never| match never {}).boxed_unsync());
    *r.status_mut() = status;
    r
}

/// What the end of the part of a body that was read says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// There may be more.
    Full,
    /// The body ended.
    Ended,
    /// Reading it failed.
    Failed,
}

impl Shared {
    pub fn names(&self) -> MutexGuard<'_, Names> {
        self.names.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn url(&self, name: &str) -> String {
        format!("http://{}/{}/{}", self.local, self.secret, name)
    }

    fn name(&self, addr: &str, kind: Kind) -> String {
        self.names().name(addr, kind)
    }

    fn rename(&self, name: &str, ext: &str) -> String {
        self.names().rename(name, ext)
    }

    async fn serve(&self, req: Request<Incoming>) -> Response<Body> {
        let prefix = format!("/{}/", self.secret);
        let Some(name) = req.uri().path().strip_prefix(prefix.as_str()) else {
            return empty(StatusCode::NOT_FOUND);
        };
        if req.method() != Method::GET && req.method() != Method::HEAD {
            return empty(StatusCode::NOT_FOUND);
        }
        if self.refused.load(Ordering::SeqCst) {
            return empty(StatusCode::FORBIDDEN);
        }
        let Some(a) = self.names().lookup(name) else {
            return empty(StatusCode::NOT_FOUND);
        };
        let range = req.headers().get(header::RANGE).cloned();
        let head = req.method() == Method::HEAD;
        let passed = tokio::time::timeout(self.answer_time, self.pass(range, head, a)).await;
        let passed = passed.unwrap_or_else(|_| Err((StatusCode::GATEWAY_TIMEOUT, "it took too long".to_owned())));
        match passed {
            Ok(r) => r,
            Err((status, why)) => {
                // What the stream's server gave that wasn't passed on, for the log, without its address.
                tracing::debug!(%why, "a live stream's server gave something that wasn't passed on");
                empty(status)
            }
        }
    }

    /// Asks the stream's server, then hands on what it may.
    async fn pass(
        &self,
        range: Option<HeaderValue>,
        head_only: bool,
        a: Address,
    ) -> Result<Response<Body>, (StatusCode, String)> {
        let bad = |status: StatusCode, why: &str| (status, why.to_owned());
        let url = Url::parse(&a.addr).map_err(|_| bad(StatusCode::BAD_GATEWAY, "that isn't an address"))?;
        let mut headers = HeaderMap::new();
        for (k, v) in &self.headers {
            if !is_connection_header(k) {
                headers.append(k.clone(), v.clone());
            }
        }
        if !self.ua.is_empty()
            && let Ok(v) = HeaderValue::from_str(&self.ua)
        {
            headers.insert(header::USER_AGENT, v);
        }
        if let Some(r) = range {
            headers.insert(header::RANGE, r);
        }
        let res = self
            .upstream
            .get(UpstreamRequest { url, headers })
            .await
            .map_err(|e: UpstreamError| bad(StatusCode::BAD_GATEWAY, &e.to_string()))?;
        let (status, res_headers, final_url) = (res.status, res.headers, res.url);
        let mut body = res.body;
        let (mut head, mut extra, end) = sniff(&mut body).await;
        if a.kind == Kind::Playlist || looks_like_hls(&head) {
            if a.kind == Kind::Segment {
                return Err(bad(StatusCode::BAD_GATEWAY, "a segment turned out to be a playlist"));
            }
            return self
                .pass_playlist(status, &final_url, std::mem::take(&mut head), std::mem::take(&mut extra), end, body)
                .await;
        }
        if a.kind == Kind::Segment && looks_like_manifest(&head) {
            return Err(bad(StatusCode::BAD_GATEWAY, "a segment turned out to be a text file"));
        }
        if head_is_scrambled(&head) {
            self.stop(SCRAMBLED_REASON);
            return Ok(empty(StatusCode::FORBIDDEN));
        }
        if let Some(from) = &a.from
            && status.is_success()
            && let Some(codec) = picture::of_head(&head)
        {
            self.picture(|p| p.seen(from, codec));
        }
        let mut out = Response::new(Empty::new().map_err(|never| match never {}).boxed_unsync());
        *out.status_mut() = status;
        for k in [header::CONTENT_TYPE, header::CONTENT_LENGTH, header::CONTENT_RANGE, header::ACCEPT_RANGES] {
            if let Some(v) = res_headers.get(&k) {
                out.headers_mut().insert(k, v.clone());
            }
        }
        if head_only {
            return Ok(out);
        }
        *out.body_mut() = pass_on(head, extra, end, body);
        Ok(out)
    }

    async fn pass_playlist(
        &self,
        status: StatusCode,
        base: &Url,
        head: Vec<u8>,
        extra: Bytes,
        mut end: End,
        mut res_body: Body,
    ) -> Result<Response<Body>, (StatusCode, String)> {
        let mut body = head;
        if end == End::Full {
            // The rest, up to one byte more than a playlist may hold.
            let limit = MAX_GATE_PLAYLIST + 1;
            let mut chunk = Some(extra);
            while body.len() < limit {
                let data = match chunk.take() {
                    Some(c) if !c.is_empty() => c,
                    _ => match next_data(&mut res_body).await {
                        Ok(Some(d)) => d,
                        Ok(None) => {
                            end = End::Ended;
                            break;
                        }
                        Err(()) => {
                            end = End::Failed;
                            break;
                        }
                    },
                };
                let take = data.len().min(limit - body.len());
                body.extend_from_slice(&data[..take]);
            }
        }
        // What arrived is read whatever came with it: a key in a playlist that was cut short, or that
        // came with an error, is still a key.
        match self.rewrite(base, &body) {
            Ok(Rewrite::Refused(why)) => {
                self.stop(why);
                Ok(empty(StatusCode::FORBIDDEN))
            }
            Err(e) => Err((StatusCode::BAD_GATEWAY, e.to_string())),
            Ok(Rewrite::Allowed(out)) => {
                if status != StatusCode::OK {
                    return Ok(empty(status));
                }
                if body.len() > MAX_GATE_PLAYLIST {
                    return Err((StatusCode::BAD_GATEWAY, "a playlist too long to read".to_owned()));
                }
                if end == End::Failed {
                    return Err((StatusCode::BAD_GATEWAY, "a playlist could not be read to its end".to_owned()));
                }
                let mut r = full(StatusCode::OK, out);
                r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/vnd.apple.mpegurl"));
                r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                Ok(r)
            }
        }
    }

    /// Notes what was said of a picture, and tells when that is a change.
    fn picture(&self, note: impl FnOnce(&mut Pictures) -> bool) {
        let changed = note(&mut self.pictures.lock().unwrap_or_else(PoisonError::into_inner));
        if changed && let Some(tell) = &self.changed {
            tell();
        }
    }

    fn stop(&self, why: &str) {
        if self.refused.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
            (self.refuse)(why);
        }
    }

    /// Reads a playlist. It gives back the playlist FFmpeg may see, or why the stream may not be
    /// played. Lines are built again rather than copied, so what FFmpeg reads is only what was read here.
    pub fn rewrite(&self, base: &Url, b: &[u8]) -> Result<Rewrite, GateError> {
        let text = String::from_utf8_lossy(b);
        let mut buf = String::new();
        let mut next = Kind::Segment;
        let mut mapped = false;
        let mut declared = None;
        for line in strip_bom(&text).split_inclusive('\n') {
            let l = line.trim();
            if l.is_empty() {
                continue;
            }
            if l.starts_with("#EXT-X-KEY:") || l.starts_with("#EXT-X-SESSION-KEY:") {
                if let Some(why) = hls_key_protection(l) {
                    return Ok(Rewrite::Refused(why));
                }
                if l.starts_with("#EXT-X-KEY:") {
                    buf.push_str("#EXT-X-KEY:METHOD=NONE\n");
                }
                continue;
            }
            if l.starts_with("#EXT-X-MAP:") {
                mapped = true;
                buf.push_str(&self.rewrite_attrs(base, l, "#EXT-X-MAP:", Kind::Segment, ".mp4")?);
                buf.push('\n');
                continue;
            }
            if l.starts_with("#EXT-X-MEDIA:") {
                buf.push_str(&self.rewrite_attrs(base, l, "#EXT-X-MEDIA:", Kind::Playlist, "")?);
                buf.push('\n');
                continue;
            }
            if l.starts_with("#EXT-X-STREAM-INF:") {
                next = Kind::Playlist;
                let attrs = parse_hls_attrs(l.strip_prefix("#EXT-X-STREAM-INF:").unwrap_or(l));
                declared = attrs.iter().find(|a| a.key == "CODECS").and_then(|a| picture::of_codecs(&a.value));
                buf.push_str(l);
                buf.push('\n');
                continue;
            }
            if l.starts_with('#') {
                if keeps_tag(l) {
                    buf.push_str(l);
                    buf.push('\n');
                }
                continue;
            }
            let addr = gate_resolve(base, l)?;
            let mut name = self.name(&addr, next);
            if mapped && next == Kind::Segment && name.ends_with(".ts") {
                name = self.rename(&name, ".m4s");
            }
            if next == Kind::Segment {
                self.names().listed(&name, base.as_str());
            } else if let Some(codec) = declared.take() {
                self.picture(|p| p.declared(&addr, codec));
            }
            buf.push_str(&self.url(&name));
            buf.push('\n');
            next = Kind::Segment;
        }
        Ok(Rewrite::Allowed(buf.into_bytes()))
    }

    /// Builds a tag again with its URI at the gate.
    fn rewrite_attrs(&self, base: &Url, l: &str, tag: &str, kind: Kind, ext: &str) -> Result<String, GateError> {
        let attrs: Vec<HlsAttr> = parse_hls_attrs(l.strip_prefix(tag).unwrap_or(l));
        let mut b = String::from(tag);
        for (i, a) in attrs.iter().enumerate() {
            if i > 0 {
                b.push(',');
            }
            if a.key != "URI" {
                b.push_str(&a.raw);
                continue;
            }
            let addr = gate_resolve(base, &a.value)?;
            let mut name = self.name(&addr, kind);
            if !ext.is_empty() && name.ends_with(".ts") {
                name = self.rename(&name, ext);
            }
            if kind == Kind::Segment {
                self.names().listed(&name, base.as_str());
            }
            b.push_str(&format!("URI=\"{}\"", self.url(&name)));
        }
        Ok(b)
    }
}

/// Finds what a playlist's line means, for web addresses only.
fn gate_resolve(base: &Url, reference: &str) -> Result<String, GateError> {
    let mut u = base.join(reference).map_err(|_| GateError::NotAnAddress)?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none_or(str::is_empty) {
        return Err(GateError::NotAWebAddress);
    }
    u.set_fragment(None);
    Ok(u.to_string())
}

/// The next piece of data of a body, or `None` at its end.
async fn next_data(body: &mut Body) -> Result<Option<Bytes>, ()> {
    loop {
        match body.frame().await {
            None => return Ok(None),
            Some(Err(_)) => return Err(()),
            Some(Ok(frame)) => {
                if let Ok(data) = frame.into_data() {
                    return Ok(Some(data));
                }
            }
        }
    }
}

/// Reads the first [`GATE_SNIFF`] bytes of a body, which are looked at before any is passed on. What
/// came with the last piece beyond that comes back too.
async fn sniff(body: &mut Body) -> (Vec<u8>, Bytes, End) {
    let mut head = Vec::with_capacity(GATE_SNIFF.min(8 << 10));
    while head.len() < GATE_SNIFF {
        match next_data(body).await {
            Ok(None) => return (head, Bytes::new(), End::Ended),
            Err(()) => return (head, Bytes::new(), End::Failed),
            Ok(Some(data)) => {
                let take = data.len().min(GATE_SNIFF - head.len());
                head.extend_from_slice(&data[..take]);
                if take < data.len() {
                    return (head, data.slice(take..), End::Full);
                }
            }
        }
    }
    (head, Bytes::new(), End::Full)
}

/// What was read, then the rest of the body as it comes, never held whole.
fn pass_on(head: Vec<u8>, extra: Bytes, end: End, rest: Body) -> Body {
    enum Tail {
        Body(Body),
        Fail,
        Done,
    }
    let mut chunks = VecDeque::new();
    if !head.is_empty() {
        chunks.push_back(Bytes::from(head));
    }
    if !extra.is_empty() {
        chunks.push_back(extra);
    }
    let tail = match end {
        End::Full => Tail::Body(rest),
        End::Ended => Tail::Done,
        End::Failed => Tail::Fail,
    };
    let stream = stream::unfold((chunks, tail), |(mut chunks, tail)| async move {
        if let Some(c) = chunks.pop_front() {
            return Some((Ok(Frame::data(c)), (chunks, tail)));
        }
        match tail {
            Tail::Done => None,
            Tail::Fail => Some((Err(io::Error::other("the stream's server stopped answering")), (chunks, Tail::Done))),
            Tail::Body(mut body) => match body.frame().await {
                None => None,
                Some(Err(e)) => Some((Err(e), (chunks, Tail::Done))),
                Some(Ok(f)) => Some((Ok(f), (chunks, Tail::Body(body)))),
            },
        }
    });
    StreamBody::new(stream).boxed_unsync()
}
