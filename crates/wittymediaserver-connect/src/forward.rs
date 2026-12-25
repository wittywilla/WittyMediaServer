// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Forwarding a device's HTTP stream to the server's own listener, with the headers that say who it is.
//!
//! Each stream carries one request. The first request's head is read, every header the device might have forged is
//! taken off, the helper's own are added, and `Connection: close` is made the rule, so that nothing a device sends after
//! its request can reach the server as an ordinary request from this computer (which would count as being at home).
//! What follows the head, the request's body and the whole answer, passes through untouched.

use std::{
    io,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    time::Instant,
};
use wms_p2p::{DEVICE_HEADER, PATH_HEADER, SECRET_HEADER, WEB_HEADER};

/// The most a request's head may take, as the Go server's HTTP listener allowed.
pub const MAX_HEAD: usize = 64 << 10;

/// An answer of this program's own to a request that can't go on, as the server's errors look, so that an app shows its
/// words. `code` is also in the `X-Witty-Connect-Error` header.
pub fn refusal(status: &str, code: &str, title: &str, detail: &str) -> Vec<u8> {
    let number = status.split(' ').next().and_then(|n| n.parse::<u16>().ok()).unwrap_or(502);
    let body = serde_json::json!({ "title": title, "status": number, "code": code, "detail": detail }).to_string();
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/problem+json\r\nX-Witty-Connect-Error: {code}\r\n\
         Cache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// How long a device has to send the head of its request.
pub const HEAD_WAIT: Duration = Duration::from_secs(15);

/// Why a head was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Longer than [`MAX_HEAD`].
    TooLong,
    /// Not a head that can be read the same way by every HTTP program: a bare line feed or carriage return, a zero
    /// byte, a folded header or a line with no colon.
    Odd,
}

/// Reads up to the end of a request's head. Returns the head (with its blank line) and what came after it.
pub async fn read_head<R: AsyncRead + Unpin>(from: &mut R) -> Result<(Vec<u8>, Vec<u8>), io::Result<Refused>> {
    let mut buffer: Vec<u8> = Vec::with_capacity(2048);
    let mut chunk = [0_u8; 4096];
    let mut scanned = 0;
    loop {
        // Only what is new is searched, from three bytes back in case the end of a head was split across two reads.
        let from_here = scanned;
        if let Some(at) = buffer[from_here..].windows(4).position(|w| w == b"\r\n\r\n") {
            let end = from_here + at + 4;
            let rest = buffer.split_off(end);
            return Ok((buffer, rest));
        }
        if buffer.len() > MAX_HEAD {
            return Err(Ok(Refused::TooLong));
        }
        scanned = buffer.len().saturating_sub(3);
        match from.read(&mut chunk).await {
            Ok(0) => return Err(Err(io::ErrorKind::UnexpectedEof.into())),
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(e) => return Err(Err(e)),
        }
    }
}

/// Rewrites a request's head for the server: the device's own `x-witty-*` headers are dropped, the helper's three are
/// added, and the connection is made to close after this request: it is the only one that is known to be the device's. What comes from a web page (`web`) is marked so, and has no cookies.
pub fn rewrite_head(head: &[u8], secret: &str, device: &str, path: &str, web: bool) -> Result<Vec<u8>, Refused> {
    if head.len() > MAX_HEAD {
        return Err(Refused::TooLong);
    }
    if head.contains(&0) {
        return Err(Refused::Odd);
    }
    for (i, b) in head.iter().enumerate() {
        let next = head.get(i + 1);
        let before = i.checked_sub(1).and_then(|j| head.get(j));
        match b {
            b'\n' if before != Some(&b'\r') => return Err(Refused::Odd),
            b'\r' if next != Some(&b'\n') => return Err(Refused::Odd),
            _ => {}
        }
    }
    let body = head.strip_suffix(b"\r\n\r\n").ok_or(Refused::Odd)?;
    let mut lines = body.split(|b| *b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l));
    let request_line = lines.next().ok_or(Refused::Odd)?;
    if request_line.is_empty() || request_line.starts_with(b" ") {
        return Err(Refused::Odd);
    }
    let mut kept: Vec<&[u8]> = Vec::new();
    for line in lines {
        if line.first().is_some_and(|b| *b == b' ' || *b == b'\t') {
            return Err(Refused::Odd);
        }
        let colon = line.iter().position(|b| *b == b':').ok_or(Refused::Odd)?;
        let name = line[..colon].trim_ascii().to_ascii_lowercase();
        match name.as_slice() {
            n if n.starts_with(b"x-witty-") => {}
            // The server never changes to another protocol, and a second request would carry none of the headers below.
            b"upgrade" | b"connection" | b"keep-alive" | b"proxy-connection" => {}
            b"cookie" if web => {}
            _ => kept.push(line),
        }
    }
    let mut out = Vec::with_capacity(head.len() + 200);
    out.extend_from_slice(request_line);
    out.extend_from_slice(b"\r\n");
    for line in kept {
        out.extend_from_slice(line);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"Connection: close\r\n");
    for (name, value) in [(SECRET_HEADER, secret), (DEVICE_HEADER, device), (PATH_HEADER, path)] {
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(b": ");
        out.extend_from_slice(value.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    if web {
        out.extend_from_slice(WEB_HEADER.as_bytes());
        out.extend_from_slice(b": 1\r\n");
    }
    out.extend_from_slice(b"\r\n");
    Ok(out)
}

/// Sends the rewritten head and everything after it to `server`, and passes bytes both ways until either end is done.
/// Returns how many bytes went each way: to the server, and back to the device.
pub async fn pipe<D, S>(device: &mut D, server: &mut S, head: &[u8], rest: &[u8]) -> io::Result<(u64, u64)>
where
    D: AsyncRead + AsyncWrite + Unpin,
    S: AsyncRead + AsyncWrite + Unpin,
{
    server.write_all(head).await?;
    server.write_all(rest).await?;
    let (up, down) = tokio::io::copy_bidirectional(device, server).await?;
    Ok((up + rest.len() as u64, down))
}

/// How much may be sent ahead of the limit, so that pages and the start of a film don't wait.
const AHEAD: Duration = Duration::from_secs(2);

/// One limit that several streams share: how fast everything sent through relays goes, altogether.
#[derive(Debug, Default)]
pub struct Pace {
    /// When all that was sent so far is paid for.
    paid: Mutex<Option<Instant>>,
}

impl Pace {
    /// Counts `bytes` as sent at `kbps` kilobits a second, and says how long to wait before sending them. 0 is no
    /// limit. A time without sending isn't saved up beyond [`AHEAD`].
    pub(crate) fn wait_for(&self, bytes: usize, kbps: u32, now: Instant) -> Duration {
        let mut paid = self.paid.lock().unwrap_or_else(PoisonError::into_inner);
        if kbps == 0 {
            *paid = None;
            return Duration::ZERO;
        }
        let takes = Duration::from_secs_f64(bytes as f64 * 8.0 / (f64::from(kbps) * 1000.0));
        let until = paid.map_or(now, |at| at.max(now)) + takes;
        *paid = Some(until);
        until.saturating_duration_since(now).saturating_sub(AHEAD)
    }
}

/// [`pipe`], with what goes back to the device kept to a pace. `kbps` is asked for each piece, so a new limit counts for
/// streams that are running.
pub async fn pipe_paced<D, S>(
    device: &mut D,
    server: &mut S,
    head: &[u8],
    rest: &[u8],
    pace: &Pace,
    kbps: impl Fn() -> u32,
) -> io::Result<(u64, u64)>
where
    D: AsyncRead + AsyncWrite + Unpin,
    S: AsyncRead + AsyncWrite + Unpin,
{
    server.write_all(head).await?;
    server.write_all(rest).await?;
    let (mut from_device, mut to_device) = tokio::io::split(device);
    let (mut from_server, mut to_server) = tokio::io::split(server);
    let up = async {
        let sent = tokio::io::copy(&mut from_device, &mut to_server).await?;
        to_server.shutdown().await?;
        Ok::<_, io::Error>(sent)
    };
    let down = async {
        let (mut buffer, mut sent) = (vec![0_u8; 16 << 10], 0);
        loop {
            let n = from_server.read(&mut buffer).await?;
            if n == 0 {
                to_device.shutdown().await?;
                return Ok::<_, io::Error>(sent);
            }
            let wait = pace.wait_for(n, kbps(), Instant::now());
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
            to_device.write_all(&buffer[..n]).await?;
            to_device.flush().await?;
            sent += n as u64;
        }
    };
    let (up, down) = tokio::try_join!(up, down)?;
    Ok((up + rest.len() as u64, down))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_through_relays_shares_one_pace() {
        let (pace, start) = (Pace::default(), Instant::now());
        // 800 kbps is 100,000 bytes a second: two seconds' worth go at once, whoever sends them.
        assert_eq!(pace.wait_for(100_000, 800, start), Duration::ZERO);
        assert_eq!(pace.wait_for(100_000, 800, start), Duration::ZERO);
        assert_eq!(pace.wait_for(100_000, 800, start), Duration::from_secs(1));
        assert_eq!(pace.wait_for(100_000, 800, start), Duration::from_secs(2));
        // A long rest gives back the two seconds, and no more.
        let later = start + Duration::from_secs(3600);
        assert_eq!(pace.wait_for(300_000, 800, later), Duration::from_secs(1));
        // Taking the limit away forgets what was owed.
        assert_eq!(pace.wait_for(1 << 30, 0, later), Duration::ZERO);
        assert_eq!(pace.wait_for(100_000, 800, later), Duration::ZERO);
    }

    #[tokio::test]
    async fn a_paced_answer_arrives_whole_and_no_faster_than_the_limit() {
        let (mut device, mut near) = tokio::io::duplex(64 << 10);
        let (mut far, mut server) = tokio::io::duplex(64 << 10);
        let answer = vec![7_u8; 50_000];
        let sent = answer.clone();
        let began = Instant::now();
        let serve = async move {
            let mut asked = Vec::new();
            server.read_to_end(&mut asked).await.expect("the request");
            server.write_all(&sent).await.expect("the answer");
            asked
        };
        let watch = async {
            device.write_all(b" and more").await.expect("more");
            device.shutdown().await.expect("the end");
            let mut got = Vec::new();
            device.read_to_end(&mut got).await.expect("the answer");
            got
        };
        // 160 kbps is 20,000 bytes a second: 50,000 take 2.5 seconds, two of which are given.
        let pace = Pace::default();
        let pipe = pipe_paced(&mut near, &mut far, b"head", b" rest", &pace, || 160);
        let (asked, got, moved) = tokio::join!(serve, watch, pipe);
        assert_eq!(asked, b"head rest and more");
        assert!(got == answer);
        assert_eq!(moved.expect("piped"), (14, 50_000));
        assert!(began.elapsed() >= Duration::from_millis(450), "{:?}", began.elapsed());
    }

    fn text(bytes: Vec<u8>) -> String {
        String::from_utf8(bytes).expect("text")
    }

    #[test]
    fn forged_headers_go_and_the_real_ones_come() {
        let head = b"GET /api/v2/me HTTP/1.1\r\nHost: x\r\nX-Witty-Device: forged\r\nx-witty-secret: guess\r\nX-WITTY-PATH: local\r\nConnection: keep-alive\r\nAccept: */*\r\n\r\n";
        let out = text(rewrite_head(head, "s3cret", "12D3KooWdevice", "relayed", false).expect("rewrites"));
        assert_eq!(
            out,
            "GET /api/v2/me HTTP/1.1\r\nHost: x\r\nAccept: */*\r\nConnection: close\r\nx-witty-secret: s3cret\r\nx-witty-device: 12D3KooWdevice\r\nx-witty-path: relayed\r\n\r\n"
        );
    }

    #[test]
    fn a_web_page_is_marked_and_sends_no_cookies() {
        let head = b"GET /a HTTP/1.1\r\nHost: x\r\nCookie: a=b\r\nX-Witty-Web: 0\r\n\r\n";
        let page = text(rewrite_head(head, "s", "d", "direct", true).expect("rewrites"));
        assert!(page.ends_with("x-witty-path: direct\r\nx-witty-web: 1\r\n\r\n") && !page.contains("ookie"), "{page}");
        let app = text(rewrite_head(head, "s", "d", "direct", false).expect("rewrites"));
        assert!(app.contains("Cookie: a=b") && !app.to_lowercase().contains("x-witty-web"), "{app}");
    }

    #[test]
    fn nothing_keeps_the_connection_open_for_a_second_request() {
        let head =
            b"GET /ws HTTP/1.1\r\nHost: x\r\nUpgrade: x\r\nConnection: keep-alive\r\nconnection: Upgrade\r\n\r\n";
        let out = text(rewrite_head(head, "s", "d", "direct", false).expect("rewrites"));
        assert!(out.contains("Connection: close\r\n"), "{out}");
        assert!(!out.contains("pgrade") && !out.contains("keep-alive"), "{out}");
    }

    #[test]
    fn a_head_that_two_programs_could_read_differently_is_refused() {
        for head in [
            &b"GET / HTTP/1.1\nHost: x\r\n\r\n"[..],
            b"GET / HTTP/1.1\r\nHost: x\r\nX-Foo: a\nx-witty-device: forged\r\n\r\n",
            b"GET / HTTP/1.1\r\nHost: x\rX-Foo: a\r\n\r\n",
            b"GET / HTTP/1.1\r\nHost: x\r\n x-witty-device: folded\r\n\r\n",
            b"GET / HTTP/1.1\r\nHost x\r\n\r\n",
            b"GET / HTTP/1.1\r\nHost: x\0\r\n\r\n",
        ] {
            assert_eq!(
                rewrite_head(head, "s", "d", "direct", false),
                Err(Refused::Odd),
                "{}",
                String::from_utf8_lossy(head)
            );
        }
        let long = format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(MAX_HEAD));
        assert_eq!(rewrite_head(long.as_bytes(), "s", "d", "direct", false), Err(Refused::TooLong));
    }

    #[tokio::test]
    async fn the_head_is_read_up_to_its_end_and_the_rest_is_kept() {
        let mut wire: &[u8] = b"POST /x HTTP/1.1\r\nContent-Length: 3\r\n\r\nabcGET /y HTTP/1.1\r\n\r\n";
        let (head, rest) = read_head(&mut wire).await.expect("a head");
        assert!(head.ends_with(b"3\r\n\r\n"));
        assert!(rest.starts_with(b"abcGET"));
        let mut short: &[u8] = b"GET / HTT";
        assert!(read_head(&mut short).await.is_err());
        let mut endless = tokio::io::repeat(b'a');
        assert!(matches!(read_head(&mut endless).await, Err(Ok(Refused::TooLong))));
    }
}
