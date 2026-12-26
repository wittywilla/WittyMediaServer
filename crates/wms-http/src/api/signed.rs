// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Short-lived signed addresses a player or a reader can fetch without a session: a stream from outside that a page's
//! own source named, and the file of a book.
//!
//! There is no way to ask for an address of an outside stream: the server makes one only while it writes out a page or
//! a command's answer that names it, so this is no open proxy. Each address is for one sign-in and one thing, and every
//! use looks at that sign-in again. Outside streams are fetched from public addresses only.
//!
//! Nobody can tell from an outside address whose page named it, or whether that page would still be shown. So one works
//! only while the person's limits, the modules' switches with them, are the ones it was made under: after any change the
//! page is asked for again, and names only what they may have now.

use std::{
    collections::HashMap,
    fmt::Write as _,
    net::IpAddr,
    sync::{Mutex, OnceLock, PoisonError},
    time::{Duration, Instant},
};

use axum::{body::Body, response::Response};
use bytes::Bytes;
use http::{HeaderValue, StatusCode, Uri, header};
use jiff::Timestamp;
use serde_json::Value;
use sha2::{Digest, Sha256};
use witty_client_api::{BASE_PATH, Secret, types::SignedAddress};
use wms_api::{Outcome, Problem, server::AddressesApi};
use wms_library::{self as lib, ItemKind};
use wms_net::{AddressFilter, Client, Options, ProxyMode, Redirects, Request};

use super::{library_problem, number, offline::send_range, problem};
use crate::{App, Caller};

/// How long an address of an outside stream works. A station may be left on for an evening.
const STREAM: Duration = Duration::from_secs(6 * 3600);
/// How often the limits are looked at again while an outside stream is handed on.
const LOOK: Duration = Duration::from_secs(10);
/// How long an address of a book's file works.
const BOOK: Duration = Duration::from_secs(3600);
/// The most addresses held at once.
const MOST: usize = 20_000;
/// The longest outside address that is signed.
const MOST_URL: usize = 4096;
/// The most bytes of a playlist.
const MOST_PLAYLIST: u64 = 2 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Outside(String),
    Book(i64),
}

/// Whom an address is for: a sign-in, and a sum of what the person may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Holder {
    session: i64,
    may: [u8; 32],
}

impl Holder {
    pub(crate) fn of(viewer: &wms_core::Viewer) -> Holder {
        let mut sum = Sha256::new();
        sum.update(viewer.account.role.to_string());
        // Limits are plain words and numbers, which can always be written.
        sum.update(serde_json::to_vec(&viewer.limits).unwrap_or_default());
        Holder { session: viewer.session, may: sum.finalize().into() }
    }

    fn sum(&self, sum: &mut Sha256) {
        sum.update(self.session.to_le_bytes());
        sum.update(self.may);
    }
}

#[derive(Debug)]
struct Entry {
    holder: Holder,
    target: Target,
    expires: Instant,
}

/// The addresses that work now. They are made new at every start.
pub(crate) struct Signed {
    key: [u8; 32],
    all: Mutex<HashMap<String, Entry>>,
}

// Neither the key nor an address is ever written out.
impl std::fmt::Debug for Signed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Signed")
    }
}

impl Default for Signed {
    fn default() -> Signed {
        let mut key = [0u8; 32];
        // Without randomness no address can be guessed from another, so there is nothing safe to go on with.
        #[allow(clippy::expect_used)]
        getrandom::fill(&mut key).expect("the system gives random bytes");
        Signed { key, all: Mutex::default() }
    }
}

impl Signed {
    /// A short mark of this run of the server, this sign-in and its limits, for a page's tag: a page kept from another
    /// sign-in, or from before a restart or a change of the limits, holds addresses that don't work any more.
    pub(crate) fn mark(&self, holder: Holder) -> String {
        let mut sum = Sha256::new();
        sum.update(self.key);
        sum.update(b"mark");
        holder.sum(&mut sum);
        sum.finalize().iter().take(4).map(|b| format!("{b:02x}")).collect()
    }

    /// The ticket for one thing and one sign-in. Asked again, it is the same one and lasts anew.
    fn sign(&self, holder: Holder, target: Target, life: Duration) -> String {
        let mut sum = Sha256::new();
        sum.update(self.key);
        holder.sum(&mut sum);
        match &target {
            Target::Outside(url) => {
                sum.update(b"o");
                sum.update(url.as_bytes());
            }
            Target::Book(item) => {
                sum.update(b"b");
                sum.update(item.to_le_bytes());
            }
        }
        let mut ticket = String::with_capacity(64);
        for byte in &sum.finalize()[..] {
            let _ = write!(ticket, "{byte:02x}");
        }
        let now = Instant::now();
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        if all.len() >= MOST && !all.contains_key(&ticket) {
            all.retain(|_, e| e.expires > now);
            if all.len() >= MOST {
                let soonest = all.iter().min_by_key(|(_, e)| e.expires).map(|(k, _)| k.clone());
                if let Some(soonest) = soonest {
                    all.remove(&soonest);
                }
            }
        }
        all.insert(ticket.clone(), Entry { holder, target, expires: now + life });
        ticket
    }

    fn open(&self, ticket: &str) -> Option<(Holder, Target)> {
        let all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        all.get(ticket).filter(|e| e.expires > Instant::now()).map(|e| (e.holder, e.target.clone()))
    }

    /// The address of this server a player may fetch `url` by, for this sign-in. `None` for one that is never fetched:
    /// not `http` or `https`, with a name and password in it, or written as an address that isn't a public one.
    fn outside(&self, holder: Holder, url: &str) -> Option<String> {
        if !may_be_fetched(url) {
            return None;
        }
        let ticket = self.sign(holder, Target::Outside(url.to_owned()), STREAM);
        Some(format!("{BASE_PATH}/streams/outside/{ticket}"))
    }

    /// [`Signed::outside`], unless what the request said names its host.
    fn unasked(&self, holder: Holder, url: &str, asked: &[&str]) -> Option<String> {
        let echoed = asked.iter().any(|a| names_host_of(a, url));
        self.outside(holder, url).filter(|_| !echoed)
    }

    /// Puts a signed address in place of every outside one that a `play` action names. One that can't be fetched loses
    /// its address. `asked` is what the request itself said: an address on a host named there may be the asker's own and
    /// not the page's source's, so it is not signed.
    pub(crate) fn sign_plays(&self, holder: Holder, document: &mut Value, asked: &[&str]) {
        match document {
            Value::Array(all) => all.iter_mut().for_each(|v| self.sign_plays(holder, v, asked)),
            Value::Object(map) => {
                let play = map.get("type").and_then(Value::as_str) == Some("play");
                let outside = map.get("url").and_then(Value::as_str).filter(|u| play && is_outside(u));
                if let Some(url) = outside.map(str::to_owned) {
                    match self.unasked(holder, &url, asked) {
                        Some(signed) => drop(map.insert("url".into(), signed.into())),
                        None => drop(map.remove("url")),
                    }
                }
                map.values_mut().for_each(|v| self.sign_plays(holder, v, asked));
            }
            _ => {}
        }
    }
}

impl wms_screens::OutsideStreams for Signed {
    fn address(&self, viewer: &wms_core::Viewer, url: &str, asked: &[&str]) -> Option<String> {
        self.unasked(Holder::of(viewer), url, asked)
    }
}

fn is_outside(url: &str) -> bool {
    let start = |p: &str| url.get(..p.len()).is_some_and(|s| s.eq_ignore_ascii_case(p));
    start("http://") || start("https://")
}

/// Whether what a request said names the host of this address, however it was written.
fn names_host_of(said: &str, url: &str) -> bool {
    let host_of = |text: &str| url::Url::parse(text).ok().and_then(|u| u.host_str().map(str::to_owned));
    let Some(host) = host_of(url) else { return true };
    let said = said.trim();
    said.to_lowercase().contains(&host)
        || host_of(said).is_some_and(|h| h == host)
        || host_of(&format!("http://{said}")).is_some_and(|h| h == host)
}

/// Whether an outside address may be signed. A name is looked at again where it leads, at every connection.
fn may_be_fetched(url: &str) -> bool {
    if url.len() > MOST_URL || !is_outside(url) {
        return false;
    }
    let Ok(parsed) = url::Url::parse(url) else { return false };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    match parsed.host_str() {
        None => false,
        Some(host) => {
            let bare = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.');
            match bare.parse::<IpAddr>() {
                Ok(ip) => wms_metadata::http::is_public_ip(ip),
                Err(_) => {
                    !(bare.eq_ignore_ascii_case("localhost") || bare.to_ascii_lowercase().ends_with(".localhost"))
                }
            }
        }
    }
}

/// The client outside streams are fetched with: public addresses only, never through a proxy that would look the name
/// up for itself.
fn client() -> Result<Client, Problem> {
    static MADE: OnceLock<Client> = OnceLock::new();
    if let Some(made) = MADE.get() {
        return Ok(made.clone());
    }
    let mut options = Options::new("WittyMediaServer");
    options.proxy = ProxyMode::Off;
    options.address_filter = Some(AddressFilter::new(wms_metadata::http::is_public_ip));
    let made = Client::new(options).map_err(|e| Problem::internal(&e))?;
    Ok(MADE.get_or_init(|| made).clone())
}

fn unreachable_source() -> Problem {
    Problem::new(StatusCode::BAD_GATEWAY, "stream_unreachable", "That stream can't be played")
}

/// What a player is given, or nothing for what it has no business with: never a page or a script, which would run as
/// this server's own.
fn stream_type(sent: &str) -> Option<HeaderValue> {
    let kind = sent.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    let fits = kind.starts_with("audio/")
        || kind.starts_with("video/")
        || matches!(
            kind.as_str(),
            "application/ogg" | "application/octet-stream" | "application/vnd.apple.mpegurl" | "application/x-mpegurl"
        );
    fits.then(|| HeaderValue::from_str(&kind).ok()).flatten()
}

fn is_playlist(kind: &str) -> bool {
    kind.to_ascii_lowercase().contains("mpegurl")
}

impl Signed {
    /// A playlist with every address in it signed for the same sign-in.
    fn playlist(&self, holder: Holder, base: &str, text: &str) -> String {
        let base = url::Url::parse(base).ok();
        let sign = |address: &str| {
            let whole = base.as_ref().and_then(|b| b.join(address).ok());
            whole.and_then(|w| self.outside(holder, w.as_str())).unwrap_or_default()
        };
        let mut out = String::with_capacity(text.len());
        for line in text.lines() {
            if line.starts_with('#') {
                match line.split_once("URI=\"").and_then(|(a, b)| b.split_once('"').map(|(u, c)| (a, u, c))) {
                    Some((before, address, after)) => {
                        let _ = write!(out, "{before}URI=\"{}\"{after}", sign(address));
                    }
                    None => out.push_str(line),
                }
            } else if !line.trim().is_empty() {
                out.push_str(&sign(line.trim()));
            }
            out.push('\n');
        }
        out
    }
}

/// The headers every answer of these addresses has.
fn guarded(answer: &mut Response) {
    let headers = answer.headers_mut();
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
}

impl App {
    /// What a ticket opens, for the sign-in it was made in as it is now. A request signed in as someone else is
    /// refused.
    async fn opened(&self, caller: &Caller, ticket: &str) -> Result<(wms_core::Viewer, Target), Problem> {
        let (holder, target) = self.signed.open(ticket).ok_or_else(Problem::not_found)?;
        let viewer = self.core.viewer_of(holder.session).await.map_err(problem)?.ok_or_else(Problem::signed_out)?;
        // An address is open to anyone who holds it, so what the server's rules ask of the sign-in is asked here.
        viewer.two_factor_met(&caller.origin).map_err(problem)?;
        if caller.viewer.as_ref().is_some_and(|other| other.account.id != viewer.account.id) {
            return Err(Problem::forbidden());
        }
        // A book is looked up again by whoever hands it on. Of an outside stream there is only this.
        if matches!(target, Target::Outside(_)) && Holder::of(&viewer) != holder {
            return Err(Problem::not_found());
        }
        Ok((viewer, target))
    }

    /// Whether whoever an address was made for is still signed in, with the same limits.
    async fn unchanged(&self, holder: Holder) -> bool {
        matches!(self.core.viewer_of(holder.session).await, Ok(Some(viewer)) if Holder::of(&viewer) == holder)
    }

    async fn outside_stream(&self, caller: &Caller, ticket: &str) -> Result<Response, Problem> {
        let (viewer, Target::Outside(url)) = self.opened(caller, ticket).await? else {
            return Err(Problem::not_found());
        };
        let holder = Holder::of(&viewer);
        let uri: Uri = url.parse().map_err(|_| unreachable_source())?;
        let mut request = Request::get(uri).follow(Redirects::new(5, |to| may_be_fetched(&to.to_string())));
        if let Some(range) = caller.range() {
            request = request.header("range", range);
        }
        let answer = client()?.send(request).await.map_err(|_| unreachable_source())?;
        let status = answer.status();
        if !matches!(status, StatusCode::OK | StatusCode::PARTIAL_CONTENT | StatusCode::RANGE_NOT_SATISFIABLE) {
            return Err(unreachable_source());
        }
        let sent = answer.header("content-type").unwrap_or("application/octet-stream").to_owned();
        let kind = stream_type(&sent).ok_or_else(unreachable_source)?;
        let mut out = if is_playlist(&sent) {
            let base = answer.uri().to_string();
            let body = answer.read_all(MOST_PLAYLIST).await.map_err(|_| unreachable_source())?;
            let text = String::from_utf8_lossy(&body);
            Response::new(Body::from(self.signed.playlist(holder, &base, &text)))
        } else {
            let kept: Vec<_> = [header::CONTENT_LENGTH, header::CONTENT_RANGE, header::ACCEPT_RANGES]
                .into_iter()
                .filter_map(|name| answer.headers().get(&name).cloned().map(|v| (name, v)))
                .collect();
            // A station goes on for hours, so the limits are looked at again while it does.
            let from = Some((answer.into_body(), self.clone(), Instant::now()));
            let pieces = futures_util::stream::unfold(from, move |from| async move {
                let (mut body, app, mut looked) = from?;
                let piece = body.chunk().await;
                if looked.elapsed() >= LOOK {
                    if !app.unchanged(holder).await {
                        return Some((Err(std::io::Error::other("the limits changed")), None));
                    }
                    looked = Instant::now();
                }
                match piece {
                    Ok(Some(piece)) => Some((Ok::<Bytes, std::io::Error>(piece), Some((body, app, looked)))),
                    Ok(None) => None,
                    Err(e) => Some((Err(std::io::Error::other(e)), None)),
                }
            });
            let mut out = Response::new(Body::from_stream(futures_util::StreamExt::fuse(pieces)));
            *out.status_mut() = status;
            out.headers_mut().extend(kept);
            out
        };
        out.headers_mut().insert(header::CONTENT_TYPE, kind);
        guarded(&mut out);
        Ok(out)
    }

    /// The file of a book or comic this person may see, and what it is sent as.
    async fn book_path(
        &self,
        viewer: &wms_core::Viewer,
        id: i64,
    ) -> Result<(std::path::PathBuf, &'static str), Problem> {
        let library: &lib::Library = &self.library;
        let item = library.item(viewer, id).await.map_err(library_problem)?;
        if !matches!(item.kind, ItemKind::Book | ItemKind::Comic) {
            return Err(Problem::new(StatusCode::NOT_FOUND, "not_a_book", "That isn't a book or a comic"));
        }
        let files = library.media_files(viewer, id).await.map_err(library_problem)?;
        let path = files.into_iter().next().map(|f| f.path).ok_or_else(Problem::not_found)?;
        let ending = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let kind = match ending.as_str() {
            "pdf" => "application/pdf",
            "epub" => "application/epub+zip",
            "cbz" => "application/vnd.comicbook+zip",
            _ => "application/octet-stream",
        };
        Ok((path, kind))
    }

    async fn book_file(&self, caller: &Caller, ticket: &str) -> Result<Response, Problem> {
        let (viewer, Target::Book(item)) = self.opened(caller, ticket).await? else {
            return Err(Problem::not_found());
        };
        // Looked at again: the profile's limits may have changed since the address was made.
        let (path, kind) = self.book_path(&viewer, item).await?;
        let size = tokio::fs::metadata(&path).await.map_err(|_| Problem::not_found())?.len();
        let mut answer = send_range(path, size, caller.range(), kind)?.into_value();
        if kind == "application/pdf" {
            // A browser's own PDF reader won't draw in a sandbox; the file may be framed by this server's pages only.
            let rules = HeaderValue::from_static("default-src 'none'; frame-ancestors 'self'");
            answer.headers_mut().insert(header::CONTENT_SECURITY_POLICY, rules);
        }
        Ok(answer)
    }
}

impl AddressesApi for App {
    async fn get_outside_stream(&self, caller: Caller, ticket: String) -> Outcome<Response> {
        Ok(self.outside_stream(&caller, &ticket).await?.into())
    }

    async fn sign_book_file(&self, caller: Caller, item_id: String) -> Outcome<SignedAddress> {
        let viewer = caller.viewer()?;
        let id = number(&item_id)?;
        self.book_path(viewer, id).await?;
        let ticket = self.signed.sign(Holder::of(viewer), Target::Book(id), BOOK);
        let ends = i64::try_from(BOOK.as_secs()).unwrap_or(0);
        let expires = Timestamp::from_second(Timestamp::now().as_second() + ends).unwrap_or(Timestamp::now());
        let url = Secret::new(format!("{BASE_PATH}/book-files/{ticket}"));
        Ok(SignedAddress { url, expires_at: expires.to_string() }.into())
    }

    async fn get_book_file(&self, caller: Caller, ticket: String) -> Outcome<Response> {
        Ok(self.book_file(&caller, &ticket).await?.into())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn holder(session: i64) -> Holder {
        Holder { session, may: [0; 32] }
    }

    fn ticket(address: &str) -> &str {
        address.rsplit('/').next().unwrap_or_default()
    }

    #[test]
    fn only_public_addresses_are_signed() {
        for bad in [
            "http://127.0.0.1/a",
            "http://localhost:9/a",
            "http://a.localhost/a",
            "http://10.0.0.2/a",
            "http://192.168.1.1/a",
            "http://169.254.169.254/latest",
            "http://[::1]/a",
            "http://[::ffff:127.0.0.1]/a",
            "http://2130706433/a",
            "http://user:pw@media.example.com/a",
            "file:///etc/passwd",
            "ftp://media.example.com/a",
            "/api/v2/items",
        ] {
            assert!(!may_be_fetched(bad), "{bad}");
        }
        assert!(may_be_fetched("https://media.example.com/live.mp3?x=1"));
    }

    #[test]
    fn a_ticket_is_for_one_address_and_one_sign_in() {
        let signed = Signed::default();
        let one = signed.outside(holder(1), "https://media.example.com/a").expect("signed");
        let other_url = signed.outside(holder(1), "https://media.example.com/b").expect("signed");
        let other_session = signed.outside(holder(2), "https://media.example.com/a").expect("signed");
        assert_ne!(one, other_url);
        assert_ne!(one, other_session);
        let other_limits = Holder { may: [1; 32], ..holder(1) };
        assert_ne!(one, signed.outside(other_limits, "https://media.example.com/a").expect("signed"));
        let opened = signed.open(ticket(&one));
        assert_eq!(opened, Some((holder(1), Target::Outside("https://media.example.com/a".into()))));
        assert_eq!(signed.open("0000"), None);
        assert_eq!(signed.open("https://media.example.com/a"), None);
        let gone = signed.sign(holder(1), Target::Book(3), Duration::ZERO);
        assert_eq!(signed.open(&gone), None, "run out");
    }

    #[test]
    fn play_actions_get_signed_addresses_and_nothing_else_does() {
        let signed = Signed::default();
        let mut page = json!({"sections": [{"action": {"type": "play", "url": "https://media.example.com/s"}},
            {"action": {"type": "external", "url": "https://media.example.com/page"}},
            {"action": {"type": "play", "url": "http://192.168.1.1/s"}},
            {"action": {"type": "play", "url": "/api/v2/modules/x/s"}},
            {"action": {"type": "play", "url": "https://other.example.com/asked"}}]});
        signed.sign_plays(holder(7), &mut page, &["https://other.example.com/asked"]);
        let at = |n: usize| page["sections"][n]["action"].get("url").and_then(Value::as_str);
        assert!(at(0).is_some_and(|u| u.starts_with("/api/v2/streams/outside/")));
        assert_eq!(at(1), Some("https://media.example.com/page"));
        assert_eq!(at(2), None);
        assert_eq!(at(3), Some("/api/v2/modules/x/s"));
        assert_eq!(at(4), None, "what the request said is not signed");
    }

    #[test]
    fn a_host_the_request_named_is_known_however_it_is_written() {
        let url = "https://Other.example.com/live?x=1";
        for said in
            ["HTTPS://OTHER.EXAMPLE.COM/live", "other.example.com", "//other.example.com/live", "x other.example.com"]
        {
            assert!(names_host_of(said, url), "{said}");
        }
        for said in ["", "7", "jazz", "example.org"] {
            assert!(!names_host_of(said, url), "{said}");
        }
        assert!(names_host_of("bücher.example", "https://bücher.example/a"));
    }

    #[test]
    fn a_pages_tag_is_another_for_another_sign_in() {
        let signed = Signed::default();
        assert_eq!(signed.mark(holder(1)), signed.mark(holder(1)));
        assert_ne!(signed.mark(holder(1)), signed.mark(holder(2)));
        assert_ne!(signed.mark(holder(1)), Signed::default().mark(holder(1)));
    }

    #[test]
    fn a_playlist_keeps_nothing_outside() {
        let signed = Signed::default();
        let text = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key\"\nseg1.ts\nhttp://127.0.0.1/x.ts\n";
        let out = signed.playlist(holder(1), "https://media.example.com/live/a.m3u8", text);
        assert!(!out.contains("media.example.com"), "{out}");
        assert!(!out.contains("127.0.0.1"), "{out}");
        assert_eq!(out.matches("/streams/outside/").count(), 2, "{out}");
    }

    #[test]
    fn a_page_is_never_passed_on() {
        assert!(stream_type("audio/mpeg").is_some());
        assert!(stream_type("Video/MP2T; x=1").is_some());
        for bad in ["text/html", "image/svg+xml", "application/javascript", "text/plain"] {
            assert!(stream_type(bad).is_none(), "{bad}");
        }
    }

    #[tokio::test]
    async fn a_name_that_leads_home_is_not_fetched() {
        let request = Request::get(Uri::from_static("http://127.0.0.1:1/"));
        let answer = client().expect("a client").send(request).await;
        assert!(matches!(answer, Err(wms_net::Error::AddressRefused)));
    }
}
