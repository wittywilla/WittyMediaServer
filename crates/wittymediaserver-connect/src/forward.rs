// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Forwarding a device's HTTP stream to the server's own listener, with the headers that say who it is.
//!
//! Each stream carries one request. The first request's head is read, every header the device might have forged is
//! taken off, the helper's own are added, and `Connection: close` is made the rule, so that nothing a device sends after
//! its request can reach the server as an ordinary request from this computer (which would count as being at home).
//! What follows the head, the request's body and the whole answer, passes through untouched.

use std::{io, time::Duration};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use wms_p2p::{DEVICE_HEADER, PATH_HEADER, SECRET_HEADER};

/// The most a request's head may take, as the Go server's HTTP listener allowed.
pub const MAX_HEAD: usize = 64 << 10;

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
/// added, and the connection is made to close after this request, unless the device is asking to upgrade it.
pub fn rewrite_head(head: &[u8], secret: &str, device: &str, path: &str) -> Result<Vec<u8>, Refused> {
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
    let mut upgrade = false;
    let mut connection: Vec<&[u8]> = Vec::new();
    for line in lines {
        if line.first().is_some_and(|b| *b == b' ' || *b == b'\t') {
            return Err(Refused::Odd);
        }
        let colon = line.iter().position(|b| *b == b':').ok_or(Refused::Odd)?;
        let name = line[..colon].trim_ascii().to_ascii_lowercase();
        match name.as_slice() {
            n if n.starts_with(b"x-witty-") => {}
            b"upgrade" => {
                upgrade = true;
                kept.push(line);
            }
            b"connection" => connection.push(line),
            b"keep-alive" | b"proxy-connection" => {}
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
    if upgrade {
        for line in connection {
            out.extend_from_slice(line);
            out.extend_from_slice(b"\r\n");
        }
    } else {
        out.extend_from_slice(b"Connection: close\r\n");
    }
    for (name, value) in [(SECRET_HEADER, secret), (DEVICE_HEADER, device), (PATH_HEADER, path)] {
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(b": ");
        out.extend_from_slice(value.as_bytes());
        out.extend_from_slice(b"\r\n");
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

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: Vec<u8>) -> String {
        String::from_utf8(bytes).expect("text")
    }

    #[test]
    fn forged_headers_go_and_the_real_ones_come() {
        let head = b"GET /api/v2/me HTTP/1.1\r\nHost: x\r\nX-Witty-Device: forged\r\nx-witty-secret: guess\r\nX-WITTY-PATH: local\r\nConnection: keep-alive\r\nAccept: */*\r\n\r\n";
        let out = text(rewrite_head(head, "s3cret", "12D3KooWdevice", "relayed").expect("rewrites"));
        assert_eq!(
            out,
            "GET /api/v2/me HTTP/1.1\r\nHost: x\r\nAccept: */*\r\nConnection: close\r\nx-witty-secret: s3cret\r\nx-witty-device: 12D3KooWdevice\r\nx-witty-path: relayed\r\n\r\n"
        );
    }

    #[test]
    fn an_upgrade_keeps_its_connection_header() {
        let head = b"GET /ws HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n";
        let out = text(rewrite_head(head, "s", "d", "direct").expect("rewrites"));
        assert!(out.contains("Connection: Upgrade\r\n") && !out.contains("close"), "{out}");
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
            assert_eq!(rewrite_head(head, "s", "d", "direct"), Err(Refused::Odd), "{}", String::from_utf8_lossy(head));
        }
        let long = format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(MAX_HEAD));
        assert_eq!(rewrite_head(long.as_bytes(), "s", "d", "direct"), Err(Refused::TooLong));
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
