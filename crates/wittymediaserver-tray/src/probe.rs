// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Asking the server whether it answers: over plain HTTP on this computer, with the small client a second start uses
//! too. (A server that answers only over TLS is shown as not answering; its own address on 127.0.0.1 is always plain.)

use std::{path::Path, time::Duration};

use serde::Deserialize;
use wms_instance::{HEALTH_PATH, Instance, probe::http_get};

use crate::{
    machine::{Probe, valid_version},
    menu::Remote,
};

/// How long to wait for the server to answer.
const WAIT: Duration = Duration::from_millis(1500);
/// Where the server says how remote access stands.
const REMOTE_PATH: &str = "/api/v2/remote/status";

/// One GET, and the body of a good answer.
fn get(base: &str, path: &str) -> Option<Vec<u8>> {
    http_get(base.trim_end_matches('/'), path, WAIT).ok().filter(|a| a.status == 200).map(|a| a.body)
}

/// The first address in `instance.json` that the server running now answers on, to find a server that moved.
pub fn first_url(dir: &Path) -> Option<String> {
    Instance::read_info(dir).ok()?.urls.into_iter().find(|u| health(u).is_some())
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

/// Whether a server answers, which run of it (`instance`), and the newer version it knows of. Another program that
/// has the port isn't one: only an answer in the server's own words counts.
pub fn health(base: &str) -> Option<(String, Option<String>)> {
    let h: Health = serde_json::from_slice(&get(base, HEALTH_PATH)?).ok()?;
    h.ok.then(|| (h.instance, Some(h.update).filter(|u| valid_version(u))))
}

#[derive(Deserialize)]
struct RemoteStatus {
    standing: Standing,
}

#[derive(Deserialize)]
struct Standing {
    #[serde(default)]
    subject: String,
    #[serde(default)]
    summary: String,
}

/// Asks how remote access stands. The server answers its own computer without an account.
pub fn remote(base: &str) -> Option<Remote> {
    let r = serde_json::from_slice::<RemoteStatus>(&get(base, REMOTE_PATH)?).ok()?.standing;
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
    fn a_healthy_server_is_seen_with_the_update_it_names() {
        let base =
            fake::serve(vec![(HEALTH_PATH, 200, r#"{"ok":true,"instance":"abc","update":"0.10.1"}"#.into())], false);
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
                (HEALTH_PATH, 200, r#"{"ok":true}"#.into()),
                (
                    REMOTE_PATH,
                    200,
                    r#"{"standing":{"subject":"Only this network","summary":"Nothing outside can connect."}}"#.into(),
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
        let base = fake::serve(vec![(HEALTH_PATH, 503, "{}".into())], false);
        assert!(!check(&base, true).ok);
        let gone = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}", l.local_addr().unwrap())
        };
        assert!(!check(&gone, true).ok);
        assert!(!check("https://localhost:9797", false).ok, "TLS isn't spoken here");
    }

    #[test]
    fn another_program_on_the_port_is_not_the_server() {
        for body in ["<html></html>", "{}", r#"{"ok":false}"#] {
            assert!(!check(&fake::serve(vec![(HEALTH_PATH, 200, body.into())], false), false).ok, "{body}");
        }
    }

    #[test]
    fn a_server_that_moved_is_found_by_what_it_wrote() {
        let base = fake::serve(vec![(HEALTH_PATH, 200, r#"{"ok":true}"#.into())], false);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(first_url(dir.path()), None);
        let info =
            format!(r#"{{"pid":42,"version":"0.10.0","urls":["https://localhost:1","{base}"],"instance":"ab"}}"#);
        std::fs::write(dir.path().join(wms_instance::lock::INFO_FILE), info).unwrap();
        assert_eq!(first_url(dir.path()), Some(base));
    }

    #[test]
    fn remote_access_with_no_subject_is_left_out() {
        let base = fake::serve(
            vec![
                (HEALTH_PATH, 200, r#"{"ok":true}"#.into()),
                (REMOTE_PATH, 200, r#"{"standing":{"summary":"x"}}"#.into()),
            ],
            false,
        );
        assert_eq!(check(&base, true).remote, Some(None));
    }

    #[test]
    fn an_update_with_odd_characters_is_dropped() {
        let base = fake::serve(vec![(HEALTH_PATH, 200, r#"{"ok":true,"update":"1.0 <script>"}"#.into())], false);
        assert_eq!(check(&base, false).update, None);
    }
}
