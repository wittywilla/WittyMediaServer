// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A disc stream whose bytes come from a route of the module that asks, not from files. The server reads them by Range
//! over the module's own socket, looks at everything it reads for marks of scrambling, and hands them to FFmpeg from
//! an address on this computer that only it is told. Anything out of order ends the stream.

use crate::{Inner, Running, asked, transcode::mismatch};
use axum::{
    Router,
    body::{Body, Bytes},
    extract::{Path as Part, State},
    http::{HeaderMap, Request, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::StreamExt as _;
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::sync::watch;
use witty_api::Problem;

/// The most read from the module at once: whole packets of any of the disc's containers (2048, 188 and 192 bytes).
const BLOCK: u64 = 288_768 * 4;
/// How long one read may take.
const READ_TIME: Duration = Duration::from_secs(30);
/// The longest thing a route may be: more than any disc holds.
const MOST_BYTES: u64 = 128 * 1024 * 1024 * 1024;
/// How many of the ranges are looked at before anything starts.
const MOST_SAMPLED: usize = 8;
const MOST_PATH: usize = 1024;

pub(crate) type Answer<'a> = Pin<Box<dyn Future<Output = Result<Response, Problem>> + Send + 'a>>;

/// Where the bytes are asked for.
pub(crate) trait Ask: Send + Sync {
    /// Bytes `from` to `to`, both counted in.
    fn get(&self, from: u64, to: u64) -> Answer<'_>;
}

/// A stretch of the route's bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Span {
    pub(crate) offset: u64,
    pub(crate) length: u64,
}

/// A path of the module's own, and nothing that could lead anywhere else.
pub(crate) fn check_path(path: &str) -> Result<(), Problem> {
    let lower = path.to_ascii_lowercase();
    let bad = path.len() > MOST_PATH
        || !path.starts_with('/')
        || path.starts_with("//")
        || path.contains("..")
        || path.contains("://")
        || path.contains(['\\', '#'])
        || path.chars().any(|c| c.is_control() || c.is_whitespace())
        || ["%2e", "%2f", "%5c"].iter().any(|e| lower.contains(e))
        || crate::routes::climbs(path);
    if bad { Err(mismatch("media.route is a path of the module's own, starting with /, without ..")) } else { Ok(()) }
}

/// Whether the container's packets begin where the block does, as they do all through a clear one. Blank sectors are
/// let through; anything else that can't be looked at isn't.
fn begins_well(block: &[u8], transport: bool) -> bool {
    if block.iter().all(|b| *b == 0) {
        return true;
    }
    if !transport {
        return block.starts_with(&[0, 0, 1, 0xBA]);
    }
    let synced = |at: usize, size: usize| (0..3).all(|n| block.get(at + n * size).is_none_or(|b| *b == 0x47));
    synced(0, 188) || synced(4, 192)
}

fn bad_answer(why: impl Into<String>) -> Problem {
    Problem::new(502, "WM3006", "The module's bytes can't be used", why.into())
}

fn turned_off() -> Problem {
    Problem::new(403, "WM2012", "Turned off for this profile", "a parental switch turns the disc's route off")
}

/// The route, once it has said how long it is.
pub(crate) struct Source {
    ask: Box<dyn Ask>,
    pub(crate) length: u64,
    tag: String,
    transport: bool,
    /// Why the stream is over, once it is.
    broken: watch::Sender<Option<Problem>>,
}

/// One read, with everything about it held to what was asked: the length and the ETag too, once they are known.
async fn read(ask: &dyn Ask, from: u64, to: u64, known: Option<(u64, &str)>) -> Result<(Bytes, u64, String), Problem> {
    let whole = async {
        // Taken apart at once: the body can't be shared, and nothing may hold on to the whole answer while reading it.
        let (answer, body) = ask.get(from, to).await?.into_parts();
        if answer.status != StatusCode::PARTIAL_CONTENT {
            return Err(bad_answer(format!("the route answered {}, not 206", answer.status.as_u16())));
        }
        let header = |name| answer.headers.get(name).and_then(|v: &axum::http::HeaderValue| v.to_str().ok());
        if header(header::CONTENT_ENCODING).is_some() {
            return Err(bad_answer("the bytes are encoded"));
        }
        let range = header(header::CONTENT_RANGE).unwrap_or_default();
        let length = range.rsplit_once('/').and_then(|(_, n)| n.parse::<u64>().ok()).unwrap_or(0);
        if range != format!("bytes {from}-{to}/{length}") || length <= to || length > MOST_BYTES {
            return Err(bad_answer("the Content-Range isn't the one asked for"));
        }
        let tag = header(header::ETAG).filter(|t| !t.is_empty()).ok_or_else(|| bad_answer("there is no ETag"))?;
        let tag = tag.to_owned();
        if known.is_some_and(|(l, t)| l != length || t != tag) {
            return Err(bad_answer("the bytes changed while they were read"));
        }
        let want = usize::try_from(to - from + 1).map_err(|_| bad_answer("too much at once"))?;
        let mut body = body.into_data_stream();
        let mut got = Vec::with_capacity(want);
        while let Some(piece) = body.next().await {
            let piece = piece.map_err(|_| bad_answer("the read broke off"))?;
            if got.len() + piece.len() > want {
                return Err(bad_answer("more came than was asked for"));
            }
            got.extend_from_slice(&piece);
        }
        if got.len() != want {
            return Err(bad_answer("less came than was asked for"));
        }
        Ok((Bytes::from(got), length, tag))
    };
    tokio::time::timeout(READ_TIME, whole).await.map_err(|_| bad_answer("a read took too long"))?
}

fn clear(block: &[u8], transport: bool) -> Result<(), Problem> {
    let refused = |why: &str| Problem::new(403, "DISC403", "This media is copy-protected", why.to_owned());
    wms_guard::check_stream("module route", block, None).map_err(|r| refused(r.message()))?;
    if begins_well(block, transport) { Ok(()) } else { Err(refused("the bytes aren't clear packets of the disc's")) }
}

impl Source {
    /// Asks the route how long it is, and looks at the start of some of the stretches.
    pub(crate) async fn open(ask: Box<dyn Ask>, spans: &[Span], transport: bool) -> Result<Source, Problem> {
        let first = *spans.first().ok_or_else(|| mismatch("media.extents is empty"))?;
        let (_, length, tag) = read(ask.as_ref(), first.offset, first.offset, None).await?;
        if spans.iter().any(|s| s.offset.checked_add(s.length).is_none_or(|end| end > length)) {
            return Err(mismatch("media.extents reach past the end of the route's bytes"));
        }
        let source = Source { ask, length, tag, transport, broken: watch::Sender::new(None) };
        let sampled = spans.len().min(MOST_SAMPLED);
        for n in 0..sampled {
            let span = spans[n * (spans.len() - 1) / sampled.max(2).saturating_sub(1)];
            source.block(span, 0).await?;
        }
        Ok(source)
    }

    /// Block `n` of a stretch, read and looked at.
    async fn block(&self, span: Span, n: u64) -> Result<Bytes, Problem> {
        if let Some(why) = self.broken() {
            return Err(why);
        }
        let from = span.offset + n * BLOCK;
        let to = (from + BLOCK).min(span.offset + span.length) - 1;
        let got = async {
            let (bytes, ..) = read(self.ask.as_ref(), from, to, Some((self.length, &self.tag))).await?;
            clear(&bytes, self.transport)?;
            Ok(bytes)
        };
        got.await.inspect_err(|why: &Problem| {
            tracing::warn!(%why, "a module's disc stream is ended");
            // The first reason stays.
            self.broken.send_if_modified(|b| b.is_none() && b.replace(why.clone()).is_none());
        })
    }

    pub(crate) fn broken(&self) -> Option<Problem> {
        self.broken.borrow().clone()
    }

    /// Hears of it when the source stops being usable. It keeps nothing of the source alive.
    pub(crate) fn watch(&self) -> watch::Receiver<Option<Problem>> {
        self.broken.subscribe()
    }
}

/// The source and the stretches of each of the stream's parts, on an address of this computer's.
pub(crate) struct Feed {
    pub(crate) source: Arc<Source>,
    /// One address a part, in order.
    pub(crate) urls: Vec<String>,
    serving: tokio::task::JoinHandle<()>,
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

type Served = Arc<(Arc<Source>, Vec<Vec<Span>>, String)>;

impl Feed {
    pub(crate) async fn start(source: Source, parts: Vec<Vec<Span>>) -> std::io::Result<Feed> {
        let source = Arc::new(source);
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let secret: String = witty_hostkit::secret().chars().filter(char::is_ascii_alphanumeric).collect();
        let urls = (0..parts.len()).map(|n| format!("http://127.0.0.1:{port}/{secret}/{n}")).collect();
        let served: Served = Arc::new((source.clone(), parts, secret));
        let app = Router::new().route("/{secret}/{part}", axum::routing::get(part)).with_state(served);
        let serving = tokio::spawn(async move {
            if let Err(error) = axum::serve(listener, app).await {
                tracing::warn!(%error, "a module's disc stream can't be handed on");
            }
        });
        Ok(Feed { source, urls, serving })
    }
}

/// `bytes=a-` or `bytes=a-b` of something `length` long.
fn wanted(headers: &HeaderMap, length: u64) -> Option<(u64, u64)> {
    let last = length.checked_sub(1)?;
    let Some(range) = headers.get(header::RANGE) else { return Some((0, last)) };
    let (from, to) = range.to_str().ok()?.strip_prefix("bytes=")?.split_once('-')?;
    let from = from.parse::<u64>().ok()?;
    let to = if to.is_empty() { last } else { to.parse::<u64>().ok()?.min(last) };
    (from <= to).then_some((from, to))
}

async fn part(State(served): State<Served>, Part((secret, n)): Part<(String, usize)>, headers: HeaderMap) -> Response {
    let Some(spans) = served.1.get(n).filter(|_| secret == served.2).cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let length: u64 = spans.iter().map(|s| s.length).sum();
    let Some((from, to)) = wanted(&headers, length) else {
        return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
    };
    // Blocks of the stretches, from the one that holds `from`, each cut to what was asked.
    let source = served.0.clone();
    let body = futures_util::stream::try_unfold((source, spans, from), move |(source, spans, at)| async move {
        if at > to {
            return Ok(None);
        }
        let mut start = 0;
        let found = spans.iter().find(|s| {
            let here = at < start + s.length;
            if !here {
                start += s.length;
            }
            here
        });
        let Some(span) = found.copied() else { return Ok(None) };
        let n = (at - start) / BLOCK;
        let bytes = source.block(span, n).await.map_err(|p| std::io::Error::other(p.to_string()))?;
        let skip = usize::try_from(at - start - n * BLOCK).map_err(std::io::Error::other)?;
        let take = usize::try_from(to - at + 1).unwrap_or(usize::MAX).min(bytes.len() - skip);
        let out = bytes.slice(skip..skip + take);
        let next = at + take as u64;
        Ok::<_, std::io::Error>(Some((out, (source, spans, next))))
    });
    let status = if headers.contains_key(header::RANGE) { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK };
    let described = [
        (header::ACCEPT_RANGES, "bytes".to_owned()),
        (header::CONTENT_LENGTH, (to - from + 1).to_string()),
        (header::CONTENT_RANGE, format!("bytes {from}-{to}/{length}")),
    ];
    (status, described, Body::from_stream(body)).into_response()
}

/// The calling module's own GET route, asked for whoever the call is for.
pub(crate) struct OwnRoute {
    pub(crate) inner: Weak<Inner>,
    pub(crate) module: String,
    pub(crate) running: Arc<Running>,
    pub(crate) process: String,
    pub(crate) path: String,
    /// The route itself, which a parental switch may turn off while the disc plays.
    pub(crate) part: crate::Part,
    /// Whoever it plays for, by their account.
    pub(crate) person: i64,
    pub(crate) session: Option<i64>,
}

impl Ask for OwnRoute {
    fn get(&self, from: u64, to: u64) -> Answer<'_> {
        Box::pin(async move {
            let gone = || bad_answer("the module isn't there");
            let inner = self.inner.upgrade().ok_or_else(gone)?;
            // As they are now, for every block: turned off while it plays, the route isn't asked again, and the stream ends.
            let person = inner.server().await?.person(self.person).await?;
            if !inner.part_allowed(&self.part, &person) {
                return Err(turned_off());
            }
            let lease = self.running.processes.get(&self.process).ok_or_else(gone)?.acquire().await?;
            let asked =
                asked(&inner, &self.module, &self.running, Some(person), self.session, &self.process, READ_TIME);
            let request = Request::get(&self.path)
                .header(header::RANGE, format!("bytes={from}-{to}"))
                .body(Body::empty())
                .map_err(|_| mismatch("media.route isn't a path"))?;
            witty_hostkit::routes::forward(lease, &asked, request).await
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Answers from its bytes, with one thing wrong when told to.
    struct Fake {
        bytes: Vec<u8>,
        wrong: Arc<Mutex<&'static str>>,
    }

    impl Ask for Fake {
        fn get(&self, from: u64, to: u64) -> Answer<'_> {
            let wrong = *self.wrong.lock().unwrap();
            let mut body = self.bytes[from as usize..=to as usize].to_vec();
            let length = self.bytes.len();
            let mut range = format!("bytes {from}-{to}/{length}");
            let (mut status, mut tag) = (206, "\"a\"");
            if wrong == "off" {
                return Box::pin(async { Err(turned_off()) });
            }
            match wrong {
                "whole" => status = 200,
                "redirect" => status = 302,
                "range" => range = format!("bytes 0-{to}/{}", length + 1),
                "length" => range = format!("bytes {from}-{to}/{}", length + 188),
                "tag" => tag = "\"b\"",
                "no tag" => tag = "",
                "short" => body.truncate(body.len() - 1),
                "long" => body.push(0),
                _ => {}
            }
            Box::pin(async move {
                let answer =
                    Response::builder().status(status).header(header::CONTENT_RANGE, range).header(header::ETAG, tag);
                Ok(answer.body(Body::from(body)).unwrap())
            })
        }
    }

    /// Packets of a program stream's sectors, clear.
    fn sectors(n: usize) -> Vec<u8> {
        let mut one = vec![0u8; 2048];
        one[..4].copy_from_slice(&[0, 0, 1, 0xBA]);
        one[4] = 0x44;
        one.repeat(n)
    }

    fn all(n: u64) -> Vec<Span> {
        vec![Span { offset: 0, length: n }]
    }

    #[test]
    fn only_a_path_of_the_modules_own_is_asked() {
        assert!(check_path("/disc/1/title?n=2").is_ok());
        for bad in ["", "disc", "//other/x", "http://a/b", "/a/../b", "/a/%2E%2e/b", "/a\\b", "/a b", "/a%2fb", "/a#b"]
        {
            assert_eq!(check_path(bad).unwrap_err().code, "WM3002", "{bad:?}");
        }
    }

    #[tokio::test]
    async fn every_answer_out_of_order_is_refused_at_the_start_and_later() {
        let bytes = sectors(8);
        let n = bytes.len() as u64;
        let wrongs = ["whole", "redirect", "range", "length", "tag", "no tag", "short", "long"];
        for wrong in wrongs {
            // A new length or tag can only be told apart once the first answer has said what they are.
            if !["length", "tag"].contains(&wrong) {
                let fake = Fake { bytes: bytes.clone(), wrong: Arc::new(Mutex::new(wrong)) };
                let got = Source::open(Box::new(fake), &all(n), false).await;
                assert_eq!(got.err().unwrap().code, "WM3006", "{wrong}");
            }
            let now = Arc::new(Mutex::new(""));
            let fake = Fake { bytes: bytes.clone(), wrong: now.clone() };
            let source = Source::open(Box::new(fake), &all(n), false).await.unwrap();
            *now.lock().unwrap() = wrong;
            assert!(source.block(all(n)[0], 0).await.is_err(), "{wrong}");
            assert!(source.broken().is_some(), "{wrong}");
        }
        let fake = Fake { bytes, wrong: Arc::default() };
        assert_eq!(Source::open(Box::new(fake), &all(n + 1), false).await.err().unwrap().code, "WM3002");
    }

    #[tokio::test]
    async fn a_route_turned_off_while_the_disc_plays_ends_the_stream() {
        let (bytes, now) = (sectors(8), Arc::new(Mutex::new("")));
        let span = all(bytes.len() as u64)[0];
        let source = Source::open(Box::new(Fake { bytes, wrong: now.clone() }), &[span], false).await.unwrap();
        assert!(source.block(span, 0).await.is_ok());
        *now.lock().unwrap() = "off";
        assert_eq!(source.block(span, 0).await.unwrap_err().code, "WM2012");
        *now.lock().unwrap() = "";
        assert_eq!(source.block(span, 0).await.unwrap_err().code, "WM2012", "turned on again, it is started anew");
    }

    #[tokio::test]
    async fn whoever_watches_a_source_hears_when_it_breaks() {
        let bytes = sectors(2);
        let n = bytes.len() as u64;
        let wrong = Arc::new(Mutex::new(""));
        let fake = Fake { bytes, wrong: wrong.clone() };
        let all = Span { offset: 0, length: n };
        let source = Source::open(Box::new(fake), &[all], false).await.unwrap();
        let mut heard = source.watch();
        assert!(heard.borrow_and_update().is_none());
        *wrong.lock().unwrap() = "tag";
        let first = source.block(all, 0).await.unwrap_err();
        let why = heard.wait_for(Option::is_some).await.unwrap().clone().unwrap();
        assert_eq!(why.detail, first.detail);
        drop(source);
        assert!(heard.changed().await.is_err(), "nothing of the source is kept alive");
    }

    #[tokio::test]
    async fn bytes_that_are_not_clear_packets_are_refused() {
        let noise: Vec<u8> = (0..16_384u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8 | 1).collect();
        for transport in [false, true] {
            let fake = Fake { bytes: noise.clone(), wrong: Arc::default() };
            let got = Source::open(Box::new(fake), &all(noise.len() as u64), transport).await;
            assert_eq!(got.err().unwrap().code, "DISC403");
        }
    }

    #[test]
    fn the_range_asked_of_the_feed_is_read_strictly() {
        let range = |v: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::RANGE, v.parse().unwrap());
            wanted(&h, 100)
        };
        assert_eq!(wanted(&HeaderMap::new(), 100), Some((0, 99)));
        assert_eq!((range("bytes=10-"), range("bytes=10-200")), (Some((10, 99)), Some((10, 99))));
        for bad in ["bytes=100-", "bytes=9-8", "bytes=-5", "items=0-1"] {
            assert_eq!(range(bad), None, "{bad}");
        }
    }
}
