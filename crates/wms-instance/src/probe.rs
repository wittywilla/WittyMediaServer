// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Asking a server on this computer whether, and where, it answers.
//!
//! These calls block for at most a short while and use nothing but the standard library: a tiny HTTP/1.1 request, and a
//! single UDP question. From async code, call them on a blocking thread.

use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket},
    path::Path,
    time::{Duration, Instant},
};

use serde::Deserialize;
use time::OffsetDateTime;

use crate::{HEALTH_PATH, lock::Info};

/// How long one question to a server is given.
const ASK_TIMEOUT: Duration = Duration::from_secs(1);
/// The most of an answer that is read.
const MAX_ANSWER: usize = 16 << 10;

/// What a second start found.
#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    /// What `instance.json` said, when it said anything.
    pub info: Info,
    /// The process number of the holder, from `instance.json` or the lock.
    pub pid: u32,
    /// The address that answered the health check with this server's ID.
    pub url: String,
    /// It did, within the time given. Otherwise it's starting, or hung.
    pub answering: bool,
}

impl Default for Running {
    fn default() -> Self {
        Running {
            info: Info {
                pid: 0,
                started: OffsetDateTime::UNIX_EPOCH,
                version: String::new(),
                urls: Vec::new(),
                instance: String::new(),
                service: false,
            },
            pid: 0,
            url: String::new(),
            answering: false,
        }
    }
}

/// One answer from a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The HTTP status.
    pub status: u16,
    /// The start of the body.
    pub body: Vec<u8>,
}

/// A `GET` to `base` (`http://host:port`) for `path`. Redirects are not followed. TLS is not spoken: a server that
/// answers on TLS only is not reached this way.
pub fn http_get(base: &str, path: &str, timeout: Duration) -> std::io::Result<Answer> {
    let authority = base.strip_prefix("http://").ok_or_else(|| std::io::Error::other("only http:// can be asked"))?;
    let authority = authority.split('/').next().unwrap_or("");
    let addr = authority.to_socket_addrs()?.next().ok_or_else(|| std::io::Error::other("the address has no host"))?;
    let mut stream = TcpStream::connect_timeout(&addr, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\nAccept: application/json\r\nUser-Agent: wittymediaserver-local\r\n\r\n"
    );
    stream.write_all(request.as_bytes())?;
    let mut raw = Vec::new();
    let _ = (&mut stream).take(MAX_ANSWER as u64).read_to_end(&mut raw);
    parse_answer(&raw).ok_or_else(|| std::io::Error::other("the answer isn't HTTP"))
}

fn parse_answer(raw: &[u8]) -> Option<Answer> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..split]).ok()?;
    let mut lines = head.split("\r\n");
    let status = lines.next()?.split(' ').nth(1)?.parse().ok()?;
    let chunked = lines.any(|l| {
        let l = l.to_ascii_lowercase();
        l.starts_with("transfer-encoding:") && l.contains("chunked")
    });
    let body = &raw[split + 4..];
    Some(Answer { status, body: if chunked { unchunk(body) } else { body.to_vec() } })
}

/// The body of a chunked answer, as far as it has been read.
fn unchunk(mut rest: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(eol) = rest.windows(2).position(|w| w == b"\r\n") {
        let size = std::str::from_utf8(&rest[..eol])
            .ok()
            .and_then(|s| usize::from_str_radix(s.split(';').next()?.trim(), 16).ok());
        let Some(size) = size.filter(|n| *n > 0) else { break };
        rest = &rest[eol + 2..];
        let take = size.min(rest.len());
        out.extend_from_slice(&rest[..take]);
        if rest.len() < size + 2 {
            break;
        }
        rest = &rest[size + 2..];
    }
    out
}

/// Asks a server at `base` for its instance ID. `Some("")` is a server that answers as a WittyMediaServer does but gives
/// no ID; `None` is anything else.
pub fn health_id(base: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Health {
        #[serde(default)]
        ok: bool,
        #[serde(default)]
        instance: String,
    }
    let answer = http_get(base.trim_end_matches('/'), HEALTH_PATH, ASK_TIMEOUT).ok()?;
    if answer.status != 200 {
        return None;
    }
    let health: Health = serde_json::from_slice(&answer.body).ok()?;
    health.ok.then_some(health.instance)
}

/// Looks for the server holding `dir`, for up to `wait`. It returns what it knows even when that server doesn't
/// answer.
pub fn find(dir: &Path, wait: Duration) -> Running {
    use crate::lock::Instance;
    let deadline = Instant::now() + wait;
    let mut running = Running::default();
    let mut holder = Instance::holder(dir);
    loop {
        if let Ok(info) = Instance::read_info(dir)
            && holder.is_none_or(|pid| info.pid == pid)
        {
            running.pid = info.pid;
            for url in &info.urls {
                if let Some(id) = health_id(url)
                    && !id.is_empty()
                    && id == info.instance
                {
                    running.url = url.clone();
                    running.answering = true;
                    running.info = info;
                    return running;
                }
            }
            running.info = info;
        }
        if running.pid == 0 {
            // instance.json isn't written yet, or is a killed run's.
            running.pid = holder.unwrap_or(0);
        }
        let now = Instant::now();
        if now >= deadline {
            return running;
        }
        std::thread::sleep(Duration::from_millis(300).min(deadline - now));
        if holder.is_none() {
            holder = Instance::holder(dir);
        }
    }
}

/// The one line a start without a desktop prints before it exits.
pub fn line(running: &Running, dir: &Path) -> String {
    let dir = dir.display();
    if running.answering {
        format!(
            "WittyMediaServer is already running at {} (process {}), using the data folder {dir}.",
            running.url, running.pid
        )
    } else if running.pid != 0 {
        format!(
            "WittyMediaServer is starting or not answering (process {}), using the data folder {dir}. Try again in a moment.",
            running.pid
        )
    } else {
        format!(
            "Another WittyMediaServer is using the data folder {dir} and hasn't said where it is yet. Try again in a moment."
        )
    }
}

/// When the running server began, for the words that say how long it has run.
pub fn started(running: &Running) -> Option<OffsetDateTime> {
    (running.info.started != OffsetDateTime::UNIX_EPOCH).then_some(running.info.started)
}

// ---------------------------------------------------------------- the local question

/// Where the UDP question goes, whatever port the server's web address uses: a client can't know that yet.
pub const UDP_PORT: u16 = 9797;
/// The whole of the UDP question.
pub const UDP_QUESTION: &str = "WMS-DISCOVER/1";

/// Where a server on this computer answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    /// The port of its web address.
    pub port: u16,
    /// Whether it uses TLS there.
    pub tls: bool,
}

/// Asks a server on this computer where it answers, with the UDP question to 127.0.0.1: the port it answers on, or
/// `None` when none answers in time (or finding it is turned off). The tray app finds a background service this way,
/// whatever port that was moved to.
pub fn ask_local(timeout: Duration) -> Option<Local> {
    ask_at(SocketAddr::from(([127, 0, 0, 1], UDP_PORT)), timeout)
}

/// [`ask_local`] for a server at `addr`.
pub fn ask_at(addr: SocketAddr, timeout: Duration) -> Option<Local> {
    #[derive(Deserialize)]
    struct UdpAnswer {
        service: String,
        #[serde(default)]
        port: u32,
        #[serde(default)]
        tls: bool,
    }
    let socket = UdpSocket::bind(("127.0.0.1", 0)).ok()?;
    socket.set_read_timeout(Some(timeout)).ok()?;
    socket.set_write_timeout(Some(timeout)).ok()?;
    socket.connect(addr).ok()?;
    socket.send(UDP_QUESTION.as_bytes()).ok()?;
    let mut buf = [0u8; 2048];
    let n = socket.recv(&mut buf).ok()?;
    let answer: UdpAnswer = serde_json::from_slice(&buf[..n]).ok()?;
    let port = u16::try_from(answer.port).ok().filter(|p| *p >= 1)?;
    (answer.service == "wittymediaserver").then_some(Local { port, tls: answer.tls })
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;
    use crate::lock::{AcquireOptions, Instance, PublishInfo};

    /// A fake server on a port of its own that answers every request with `reply(path)`.
    pub(crate) fn fake_server(reply: impl Fn(&str) -> (u16, String) + Send + 'static) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let text = String::from_utf8_lossy(&buf[..n]);
                let path = text.split(' ').nth(1).unwrap_or("/").to_owned();
                let (status, body) = reply(&path);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        url
    }

    fn health(id: &'static str) -> String {
        fake_server(move |path| {
            if path == HEALTH_PATH { (200, format!(r#"{{"ok":true,"instance":"{id}"}}"#)) } else { (404, "{}".into()) }
        })
    }

    fn quick() -> AcquireOptions {
        AcquireOptions { find: Duration::from_millis(200), ..Default::default() }
    }

    #[test]
    fn find_answering() {
        let dir = tempfile::tempdir().unwrap();
        let guard = Instance::acquire(dir.path(), &quick()).unwrap();
        let url = health(Box::leak(guard.id().to_owned().into_boxed_str()));
        guard
            .publish(&PublishInfo {
                version: "1".into(),
                urls: vec!["http://127.0.0.1:1".into(), url.clone()],
                service: true,
            })
            .unwrap();
        let found = find(dir.path(), Duration::from_secs(3));
        assert!(found.answering);
        assert_eq!(found.url, url);
        assert_eq!(found.pid, std::process::id());
        assert!(found.info.service);
        assert!(line(&found, dir.path()).contains("already running at"));
        // The second start gets the same from acquire.
        let err = Instance::acquire(dir.path(), &quick()).unwrap_err();
        assert_eq!(err.address(), Some(url.as_str()));
    }

    #[test]
    fn find_not_fooled_by_another_program() {
        let dir = tempfile::tempdir().unwrap();
        let guard = Instance::acquire(dir.path(), &quick()).unwrap();
        // Another program on the port: it answers 200 but with some other ID, or not as a server at all.
        for url in [
            health("not-this-one"),
            fake_server(|_| (200, "<html>hello</html>".into())),
            fake_server(|_| (404, "{}".into())),
        ] {
            guard.publish(&PublishInfo { version: "1".into(), urls: vec![url], service: false }).unwrap();
            let found = find(dir.path(), Duration::from_millis(400));
            assert!(!found.answering);
            assert_eq!(found.pid, std::process::id());
            assert!(line(&found, dir.path()).contains("not answering"));
        }
    }

    #[test]
    fn find_with_no_info_yet() {
        let dir = tempfile::tempdir().unwrap();
        let found = find(dir.path(), Duration::from_millis(100));
        assert!(!found.answering && found.pid == 0);
        assert!(line(&found, dir.path()).contains("hasn't said where it is yet"));
    }

    #[test]
    fn health_id_reads_ids_and_old_servers() {
        assert_eq!(health_id(&health("abc")), Some("abc".into()));
        let old = fake_server(|_| (200, r#"{"ok":true}"#.into()));
        assert_eq!(health_id(&old), Some(String::new()));
        assert_eq!(health_id(&fake_server(|_| (200, r#"{"ok":false}"#.into()))), None);
        assert_eq!(health_id("http://127.0.0.1:1"), None);
        assert_eq!(health_id("https://127.0.0.1:1"), None);
    }

    #[test]
    fn chunked_answers() {
        let a = parse_answer(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n",
        )
        .unwrap();
        assert_eq!((a.status, a.body.as_slice()), (200, b"hello world".as_slice()));
        assert!(parse_answer(b"garbage").is_none());
    }

    #[test]
    fn ask_local_question() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = socket.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut buf = [0u8; 64];
            for body in [
                r#"{"service":"wittymediaserver","port":9801,"tls":true}"#,
                r#"{"service":"something-else","port":9801}"#,
                r#"{"service":"wittymediaserver","port":70000}"#,
            ] {
                let Ok((n, from)) = socket.recv_from(&mut buf) else { return };
                assert_eq!(&buf[..n], UDP_QUESTION.as_bytes());
                let _ = socket.send_to(body.as_bytes(), from);
            }
        });
        assert_eq!(ask_at(addr, Duration::from_secs(2)), Some(Local { port: 9801, tls: true }));
        assert_eq!(ask_at(addr, Duration::from_secs(2)), None, "another service");
        assert_eq!(ask_at(addr, Duration::from_secs(2)), None, "a port that doesn't exist");
        // Nobody there.
        let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
        assert_eq!(ask_at(silent.local_addr().unwrap(), Duration::from_millis(100)), None);
    }
}
