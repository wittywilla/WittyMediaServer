// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A file as an answer, in pieces when the player asks for them. Nothing is read whole: a piece goes out in chunks as the
//! connection takes them, so a stream holds one chunk of memory however big the file is.

use std::{
    io::SeekFrom,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    body::Body,
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use http::{HeaderValue, StatusCode, header};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use wms_api::Problem;
use wms_core::Playing;
use wms_media::places::Patches;

use crate::watching::{Counting, Stream};

/// What a Range header asks for, of a file this long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wanted {
    /// All of it: no Range, one that isn't about bytes, or several (which a player needn't be given as a multipart).
    All,
    /// These bytes, both ends included.
    Piece { start: u64, end: u64 },
    /// Nothing of the file lies there.
    Nothing,
}

/// Reads a Range header (RFC 9110, section 14.2) against a file of `length` bytes.
pub(crate) fn wanted(range: Option<&str>, length: u64) -> Wanted {
    let Some(spec) = range.and_then(|r| r.trim().strip_prefix("bytes=")) else { return Wanted::All };
    if spec.contains(',') {
        return Wanted::All;
    }
    let Some((from, to)) = spec.trim().split_once('-') else { return Wanted::All };
    let (from, to) = (from.trim(), to.trim());
    let last = length.saturating_sub(1);
    let piece = match (from.parse::<u64>(), to.parse::<u64>()) {
        // The last n bytes.
        (Err(_), Ok(n)) if from.is_empty() => {
            if n == 0 || length == 0 {
                return Wanted::Nothing;
            }
            (length.saturating_sub(n), last)
        }
        (Ok(start), Ok(end)) if start <= end => (start, end.min(last)),
        (Ok(start), Err(_)) if to.is_empty() => (start, last),
        // Not a range at all: a player that sends nonsense gets the file.
        _ => return Wanted::All,
    };
    if length == 0 || piece.0 >= length { Wanted::Nothing } else { Wanted::Piece { start: piece.0, end: piece.1 } }
}

/// How much goes out at a time.
const CHUNK: usize = 64 * 1024;

/// How long the sign-in behind an answer is trusted between looks at it.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// What keeps an answer going: the sign-in that asked for it, and the playback it is part of. When either is gone the
/// answer ends where it is, instead of going on to the end of the file.
pub(crate) struct Hold {
    /// The sign-in that asked, which has to still be good.
    pub login: Option<(wms_core::Core, i64)>,
    /// Closed when the playback ends.
    pub cut: Option<tokio::sync::watch::Receiver<bool>>,
    /// The playback's last use: sending counts as using it, so a long answer isn't cut for being idle.
    pub touch: Option<std::sync::Arc<std::sync::Mutex<Instant>>>,
    /// Counts what is sent, for the statistics.
    pub counting: Option<Counting>,
}

impl Hold {
    /// Nothing but the counting.
    pub(crate) fn counting(stream: Option<&std::sync::Arc<Stream>>) -> Option<Hold> {
        stream.map(|s| Hold { login: None, cut: None, touch: None, counting: Some(Counting::new(s)) })
    }

    fn cut(&self) -> bool {
        self.cut.as_ref().is_some_and(|c| c.has_changed().is_err() || *c.borrow())
    }

    async fn still_good(&self) -> bool {
        if let Some(touch) = &self.touch {
            *touch.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Instant::now();
        }
        match &self.login {
            Some((core, session)) => core.session_alive(*session).await.unwrap_or(true),
            None => true,
        }
    }
}

/// A file, or the piece of it asked for, as an answer. `playing` counts the sending against the account's screen time,
/// and ends the answer when that time is up. `hold` ends it when the sign-in or the playback ends.
pub(crate) async fn serve(
    path: &Path,
    mime: &'static str,
    range: Option<&str>,
    playing: Option<Playing>,
    hold: Option<Hold>,
) -> Result<Response, Problem> {
    serve_written(path, mime, range, playing, hold, None).await
}

/// [`serve`], with `written` standing in for some of the file's bytes.
pub(crate) async fn serve_written(
    path: &Path,
    mime: &'static str,
    range: Option<&str>,
    playing: Option<Playing>,
    hold: Option<Hold>,
    written: Option<Arc<Patches>>,
) -> Result<Response, Problem> {
    let gone = || Problem::not_found();
    let mut file = tokio::fs::File::open(path).await.map_err(|_| gone())?;
    let about = file.metadata().await.map_err(|_| gone())?;
    let length = about.len();
    // A file sent with bytes of its own left out is not the file: it is told apart.
    let mark = written.as_ref().and_then(|_| {
        let since = about.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
        HeaderValue::from_str(&format!("\"{length:x}-{:x}-noplace\"", since.as_nanos())).ok()
    });
    let (status, start, count) = match wanted(range, length) {
        Wanted::All => (StatusCode::OK, 0, length),
        Wanted::Piece { start, end } => (StatusCode::PARTIAL_CONTENT, start, end - start + 1),
        Wanted::Nothing => {
            let mut response =
                Problem::new(StatusCode::RANGE_NOT_SATISFIABLE, "bad_range", "That part isn't in the file")
                    .into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{length}")) {
                response.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            return Ok(response);
        }
    };
    if start > 0 {
        file.seek(SeekFrom::Start(start)).await.map_err(|_| gone())?;
    }
    let state = Sending { file, at: start, written, left: count, playing, hold, looked: Instant::now() };
    let body = futures_util::stream::unfold(Some(state), |state| async move {
        let mut s = state?;
        if s.left == 0 {
            return None;
        }
        if let Some(hold) = &s.hold {
            if hold.cut() {
                return None;
            }
            if s.looked.elapsed() >= LOOK_EVERY {
                s.looked = Instant::now();
                if !hold.still_good().await {
                    return None;
                }
            }
        }
        let mut chunk = vec![0u8; CHUNK.min(usize::try_from(s.left).unwrap_or(CHUNK))];
        // A pause in the reading is where time runs out: the answer ends there.
        let read = match &s.playing {
            Some(p) => {
                tokio::select! {
                    read = s.file.read(&mut chunk) => read,
                    () = p.ended() => return None,
                }
            }
            None => s.file.read(&mut chunk).await,
        };
        match read {
            Ok(0) => None,
            Ok(n) => {
                chunk.truncate(n);
                if let Some(written) = &s.written {
                    written.apply(s.at, &mut chunk);
                }
                s.at += n as u64;
                s.left -= n as u64;
                if let Some(c) = s.hold.as_ref().and_then(|h| h.counting.as_ref()) {
                    c.sent(n);
                }
                if s.playing.as_ref().is_some_and(|p| !p.sent()) {
                    return None;
                }
                Some((Ok::<_, std::io::Error>(Bytes::from(chunk)), Some(s)))
            }
            Err(e) => Some((Err(e), None)),
        }
    });
    let mut response = Response::new(Body::from_stream(futures_util::StreamExt::fuse(body)));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(count));
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    // Pieces are counted in the file's own bytes, so nothing may recode them on the way.
    headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("identity"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    if let Some(mark) = mark {
        headers.insert(header::ETAG, mark);
    }
    if status == StatusCode::PARTIAL_CONTENT
        && let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{}/{length}", start + count - 1))
    {
        headers.insert(header::CONTENT_RANGE, v);
    }
    Ok(response)
}

/// An episode's sound as its maker's site sends it, or the piece of it asked for. The answer says nothing of where it
/// comes from. `playing` and `hold` count for it and end it as they do for a file.
pub(crate) async fn serve_far(
    podcasts: &crate::podcasts::Podcasts,
    sound: &crate::podcasts::FarSound,
    range: Option<&str>,
    playing: Playing,
    hold: Hold,
) -> Result<Response, Problem> {
    let no = |words: &str| {
        Problem::new(StatusCode::BAD_GATEWAY, "podcast_site", "The episode can't be played now").detail(words)
    };
    // One plain piece is asked for, or everything.
    let range = range.map(str::trim).filter(|r| {
        r.strip_prefix("bytes=").is_some_and(|r| r.contains('-') && r.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
    });
    let far = podcasts.sound(&sound.url, range).await.map_err(no)?;
    let status = far.status();
    // "bytes 5-9/10", read and written again: nothing else of the site's words goes on.
    let piece = far.header("content-range").and_then(|v| {
        let (piece, all) = v.trim().strip_prefix("bytes ")?.split_once('/')?;
        let (from, to) = piece.split_once('-')?;
        let all = all.parse::<u64>().map_or_else(|_| "*".to_owned(), |n| n.to_string());
        Some(format!("bytes {}-{}/{all}", from.parse::<u64>().ok()?, to.parse::<u64>().ok()?))
    });
    if status == StatusCode::RANGE_NOT_SATISFIABLE {
        return Err(Problem::new(status, "bad_range", "That part isn't in the file"));
    }
    if !(status == StatusCode::OK || status == StatusCode::PARTIAL_CONTENT && piece.is_some()) {
        return Err(no("The podcast's site doesn't have it, or won't send it."));
    }
    let length = far.content_length();
    let state = (far.into_body(), playing, hold, Instant::now());
    let body = futures_util::stream::unfold(Some(state), |state| async move {
        let (mut far, playing, hold, mut looked) = state?;
        if hold.cut() {
            return None;
        }
        if looked.elapsed() >= LOOK_EVERY {
            looked = Instant::now();
            if !hold.still_good().await {
                return None;
            }
        }
        let read = tokio::select! {
            read = far.chunk() => read,
            () = playing.ended() => return None,
        };
        match read {
            Ok(None) => None,
            Ok(Some(chunk)) => {
                if let Some(c) = &hold.counting {
                    c.sent(chunk.len());
                }
                if !playing.sent() {
                    return None;
                }
                Some((Ok::<_, std::io::Error>(chunk), Some((far, playing, hold, looked))))
            }
            Err(_) => Some((Err(std::io::Error::other("the podcast's site stopped")), None)),
        }
    });
    let mut response = Response::new(Body::from_stream(futures_util::StreamExt::fuse(body)));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(sound.mime));
    headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("identity"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    if let Some(length) = length {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    }
    if let Some(piece) = piece.filter(|_| status == StatusCode::PARTIAL_CONTENT).and_then(|p| p.parse().ok()) {
        headers.insert(header::CONTENT_RANGE, piece);
        headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    }
    Ok(response)
}

struct Sending {
    file: tokio::fs::File,
    at: u64,
    written: Option<Arc<Patches>>,
    left: u64,
    playing: Option<Playing>,
    hold: Option<Hold>,
    looked: Instant,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_is_read_as_the_standard_says() {
        let w = |r: &str| wanted(Some(r), 1000);
        assert_eq!(wanted(None, 1000), Wanted::All);
        assert_eq!(w("bytes=0-99"), Wanted::Piece { start: 0, end: 99 });
        assert_eq!(w("bytes=900-"), Wanted::Piece { start: 900, end: 999 });
        assert_eq!(w("bytes=-100"), Wanted::Piece { start: 900, end: 999 });
        assert_eq!(w("bytes=-5000"), Wanted::Piece { start: 0, end: 999 }, "more than there is: all of it");
        assert_eq!(w("bytes=990-5000"), Wanted::Piece { start: 990, end: 999 }, "an end past the file is cut");
        assert_eq!(w("bytes=1000-"), Wanted::Nothing);
        assert_eq!(w("bytes=-0"), Wanted::Nothing);
        assert_eq!(w("bytes=0-1,5-6"), Wanted::All, "several pieces: the whole file");
        assert_eq!(w("bytes=9-3"), Wanted::All, "an end before the start isn't a range");
        assert_eq!(w("lines=0-1"), Wanted::All);
        assert_eq!(wanted(Some("bytes=0-"), 0), Wanted::Nothing, "an empty file has no pieces");
    }

    /// An answer already going out ends where it is when its playback does, however it ended.
    #[tokio::test]
    #[allow(clippy::unwrap_used)]
    async fn an_answer_ends_when_its_playback_does() {
        use futures_util::StreamExt as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.mp3");
        std::fs::write(&path, vec![7u8; 3 << 20]).unwrap();
        let (end, cut) = tokio::sync::watch::channel(false);
        let hold = Hold { login: None, cut: Some(cut), touch: None, counting: None };
        let response = serve(&path, "audio/mpeg", None, None, Some(hold)).await.unwrap();
        let mut body = response.into_body().into_data_stream();
        assert_eq!(body.next().await.unwrap().unwrap().len(), CHUNK);
        drop(end);
        assert!(body.next().await.is_none(), "the rest of the file isn't sent");
    }
}
