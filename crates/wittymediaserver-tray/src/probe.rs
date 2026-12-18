// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Asking the server whether it answers. The tray talks to the server on its own computer over plain HTTP, so this
//! is a small client of its own on the standard library: one request, a short wait, a small answer, no TLS and no
//! runtime. (A server that answers only over TLS is shown as not answering; the server's own address on 127.0.0.1
//! is always plain.)

use std::{
    io::{Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

use serde::Deserialize;

use crate::{
    machine::{Probe, valid_version},
    menu::Remote,
};

/// How long to wait for the server to answer.
const WAIT: Duration = Duration::from_millis(1500);
/// The most of an answer that is read.
const MOST: u64 = 64 * 1024;

/// What an address was cut into.
#[derive(Debug, PartialEq, Eq)]
struct Target {
    host: String,
    port: u16,
}

/// Cuts `http://host:port` and nothing else.
fn parse(base: &str) -> Option<Target> {
    let rest = base.strip_prefix("http://")?.trim_end_matches('/');
    if rest.contains('/') || rest.is_empty() {
        return None;
    }
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) if !host.ends_with(':') && port.chars().all(|c| c.is_ascii_digit()) && !port.is_empty() => {
            (host, port.parse().ok()?)
        }
        _ => (rest, 80),
    };
    Some(Target { host: host.trim_matches(['[', ']']).to_owned(), port })
}

/// One GET: the status and the start of the body.
pub fn get(base: &str, path: &str) -> Option<(u16, Vec<u8>)> {
    let target = parse(base)?;
    let addr = (target.host.as_str(), target.port).to_socket_addrs().ok()?.next()?;
    let mut stream = TcpStream::connect_timeout(&addr, WAIT).ok()?;
    stream.set_read_timeout(Some(WAIT)).ok()?;
    stream.set_write_timeout(Some(WAIT)).ok()?;
    let host = if target.host.contains(':') { format!("[{}]", target.host) } else { target.host.clone() };
    // One write: closing a connection with part of the request unread resets it on Windows.
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}:{}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
        target.port
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut raw = Vec::new();
    stream.take(MOST).read_to_end(&mut raw).ok().or(if raw.is_empty() { None } else { Some(0) })?;
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..split]).ok()?;
    let status = head.lines().next()?.split_whitespace().nth(1)?.parse().ok()?;
    let mut body = raw[split + 4..].to_vec();
    if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        body = unchunk(&body);
    }
    Some((status, body))
}

/// Reads a chunked body: enough for the small answers this app asks for.
fn unchunk(mut body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(eol) = body.windows(2).position(|w| w == b"\r\n") {
        let Ok(size) = usize::from_str_radix(
            std::str::from_utf8(&body[..eol]).unwrap_or("").split(';').next().unwrap_or("").trim(),
            16,
        ) else {
            break;
        };
        body = &body[eol + 2..];
        if size == 0 || body.len() < size {
            out.extend_from_slice(&body[..body.len().min(size)]);
            break;
        }
        out.extend_from_slice(&body[..size]);
        body = body.get(size + 2..).unwrap_or(&[]);
    }
    out
}

#[derive(Deserialize)]
struct Health {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    instance: String,
    #[serde(default)]
    update: String,
}

/// Asks `/api/health`: whether the server answers, and which run of it (`instance`).
pub fn health(base: &str) -> Option<(String, Option<String>)> {
    let (status, body) = get(base, "/api/health")?;
    if status != 200 {
        return None;
    }
    let h: Health =
        serde_json::from_slice(&body).unwrap_or(Health { ok: true, instance: String::new(), update: String::new() });
    let _ = h.ok;
    Some((h.instance, Some(h.update).filter(|u| valid_version(u))))
}

#[derive(Deserialize)]
struct RemoteStatus {
    #[serde(default)]
    subject: String,
    #[serde(default)]
    summary: String,
}

/// Asks how remote access stands. The server answers its own computer without an account.
pub fn remote(base: &str) -> Option<Remote> {
    let (status, body) = get(base, "/api/remote/status")?;
    if status != 200 {
        return None;
    }
    let r: RemoteStatus = serde_json::from_slice(&body).ok()?;
    (!r.subject.is_empty()).then_some(Remote { subject: r.subject, summary: r.summary })
}

/// One health check, and with `ask_remote` the remote access question too.
pub fn check(base: &str, ask_remote: bool) -> Probe {
    match health(base) {
        None => Probe { ok: false, update: None, remote: None, found_url: None },
        Some((_, update)) => Probe { ok: true, update, remote: ask_remote.then(|| remote(base)), found_url: None },
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    /// A server on 127.0.0.1 that answers every request with this status and body (chunked when asked), until the
    /// test ends. Returns its base address.
    pub fn serve(routes: Vec<(&'static str, u16, String)>, chunked: bool) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                // Read the whole request: closing with some of it unread would reset the connection on Windows.
                let mut request = Vec::new();
                let mut buf = [0u8; 512];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&buf[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&request).to_string();
                let path = request.split_whitespace().nth(1).unwrap_or("").to_owned();
                let (status, body) =
                    routes.iter().find(|r| r.0 == path).map_or((404, String::new()), |r| (r.1, r.2.clone()));
                let reply = if chunked {
                    format!(
                        "HTTP/1.1 {status} X\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n",
                        body.len()
                    )
                } else {
                    format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                };
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_addresses_are_cut_into_a_target() {
        assert_eq!(parse("http://localhost:9797"), Some(Target { host: "localhost".into(), port: 9797 }));
        assert_eq!(parse("http://127.0.0.1:1/"), Some(Target { host: "127.0.0.1".into(), port: 1 }));
        assert_eq!(parse("http://[::1]:8080"), Some(Target { host: "::1".into(), port: 8080 }));
        assert_eq!(parse("http://example"), Some(Target { host: "example".into(), port: 80 }));
        for bad in ["https://localhost:1", "localhost:1", "http://", "http://h:1/path", ""] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_healthy_server_is_seen_with_the_update_it_names() {
        let base =
            fake::serve(vec![("/api/health", 200, r#"{"ok":true,"instance":"abc","update":"0.10.1"}"#.into())], false);
        let p = check(&base, false);
        assert!(p.ok);
        assert_eq!(p.update.as_deref(), Some("0.10.1"));
        assert_eq!(p.remote, None, "it wasn't asked");
        assert_eq!(health(&base).map(|h| h.0).as_deref(), Some("abc"));
    }

    #[test]
    fn an_answer_in_chunks_is_read() {
        let base = fake::serve(
            vec![
                ("/api/health", 200, r#"{"ok":true}"#.into()),
                (
                    "/api/remote/status",
                    200,
                    r#"{"subject":"Only this network","summary":"Nothing outside can connect."}"#.into(),
                ),
            ],
            true,
        );
        let p = check(&base, true);
        assert!(p.ok);
        assert_eq!(
            p.remote,
            Some(Some(Remote { subject: "Only this network".into(), summary: "Nothing outside can connect.".into() }))
        );
    }

    #[test]
    fn an_error_status_or_no_server_is_not_answering() {
        let base = fake::serve(vec![("/api/health", 503, "{}".into())], false);
        assert!(!check(&base, true).ok);
        let gone = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}", l.local_addr().unwrap())
        };
        assert!(!check(&gone, true).ok);
        assert!(!check("https://localhost:9797", false).ok, "TLS isn't spoken here");
    }

    #[test]
    fn remote_access_with_no_subject_is_left_out() {
        let base = fake::serve(
            vec![("/api/health", 200, "{}".into()), ("/api/remote/status", 200, r#"{"summary":"x"}"#.into())],
            false,
        );
        assert_eq!(check(&base, true).remote, Some(None));
    }

    #[test]
    fn an_update_with_odd_characters_is_dropped() {
        let base = fake::serve(vec![("/api/health", 200, r#"{"ok":true,"update":"1.0 <script>"}"#.into())], false);
        assert_eq!(check(&base, false).update, None);
    }
}
