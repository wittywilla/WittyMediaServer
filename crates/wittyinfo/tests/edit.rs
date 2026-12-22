// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `wittyinfo edit`, run as the real program and asked over HTTP: who it answers, and what it changes.

#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Stdio};

use common::{png, wittyinfo};
use serde_json::{Value, json};
use wittyinfo::Info;

struct Editor {
    child: Child,
    host: String,
    key: String,
}

impl Drop for Editor {
    fn drop(&mut self) {
        // Our own child, started above.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Answer {
    status: u16,
    head: String,
    body: Vec<u8>,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

impl Editor {
    fn start(target: &Path) -> Editor {
        Editor::start_with(target, &[])
    }

    fn start_with(target: &Path, more: &[&str]) -> Editor {
        let mut child = wittyinfo()
            .arg("edit")
            .arg(target)
            .args(["--no-open", "--ffprobe", "/nowhere/ffprobe"])
            .args(more)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let url = lines
            .by_ref()
            .map(Result::unwrap)
            .find_map(|l| l.trim().strip_prefix("http://").map(str::to_owned))
            .unwrap();
        // Read the rest, so the program never finds its output closed.
        std::thread::spawn(move || lines.for_each(drop));
        let (host, key) = url.trim_end_matches('/').split_once('/').unwrap();
        Editor { host: host.to_owned(), key: key.to_owned(), child }
    }

    /// One request, written out by hand so every header is the test's to choose.
    fn send(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Answer {
        let mut s = TcpStream::connect(&self.host).unwrap();
        let mut head = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
        if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
            head.push_str(&format!("Host: {}\r\n", self.host));
        }
        for (k, v) in headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str("\r\n");
        s.write_all(head.as_bytes()).unwrap();
        // A body that is refused for its size may not be read to its end.
        let _ = s.write_all(body);
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        let end = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&out[..end]).to_ascii_lowercase();
        Answer { status: head[9..12].parse().unwrap(), head, body: out[end + 4..].to_vec() }
    }

    fn api(&self, method: &str, path: &str, body: &[u8]) -> Answer {
        let origin = format!("http://{}", self.host);
        self.send(method, &format!("/{}/api/{path}", self.key), &[("Origin", &origin)], body)
    }

    fn put(&self, info: &Value) -> Answer {
        self.api("PUT", "info", json!({ "info": info }).to_string().as_bytes())
    }
}

fn setup() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("Harbour Lights.mkv");
    fs::write(&video, b"0123456789").unwrap();
    let file = dir.path().join("Harbour Lights.wittyinfo");
    (dir, video, file)
}

#[test]
fn only_this_computers_own_page_gets_in() {
    let (_dir, video, file) = setup();
    let e = Editor::start(&video);
    assert!(e.host.starts_with("127.0.0.1:"));
    assert_eq!(e.key.len(), 48);
    let other = Editor::start(&video);
    assert_ne!(e.key, other.key, "a new key every time");

    let page = e.send("GET", &format!("/{}/", e.key), &[], b"");
    assert_eq!(page.status, 200);
    assert!(page.head.contains("content-security-policy: default-src 'none'"), "{}", page.head);
    assert!(page.head.contains("referrer-policy: no-referrer") && page.head.contains("x-frame-options: deny"));
    assert!(!page.head.contains("access-control-allow"));
    let text = String::from_utf8_lossy(&page.body);
    for asset in ["page.js", "page.css"] {
        assert!(text.contains(asset));
        let a = e.send("GET", &format!("/{}/{asset}", e.key), &[], b"");
        assert_eq!(a.status, 200);
        assert!(!String::from_utf8_lossy(&a.body).contains("https://"), "nothing is loaded from elsewhere");
    }
    assert_eq!(e.send("GET", &format!("/{}", e.key), &[], b"").status, 303);

    // Without the key, or with another, every address is refused.
    for path in [
        "/",
        "/api/info",
        "/page.js",
        "/favicon.ico",
        &format!("/{}/api/info", other.key),
        &format!("/{}x/", e.key),
        &format!("/api/info?key={}", e.key),
    ] {
        assert_eq!(e.send("GET", path, &[], b"").status, 403, "{path}");
    }
    let change = json!({"info": {"format": "wittyinfo", "version": 1}}).to_string();
    assert_eq!(e.send("PUT", "/api/info", &[], change.as_bytes()).status, 403);

    // Another name for this computer (a page that points its own at 127.0.0.1) is refused, key and all.
    let path = format!("/{}/api/info", e.key);
    let port = e.host.split(':').nth(1).unwrap();
    for host in ["evil.example", &format!("localhost:{port}"), "127.0.0.1", &format!("127.0.0.1.evil.example:{port}")] {
        assert_eq!(e.send("GET", &path, &[("Host", host)], b"").status, 421, "{host}");
    }
    // So is anything another site's page sends.
    for origin in ["https://evil.example", "null", &format!("http://localhost:{port}"), &format!("https://{}", e.host)]
    {
        assert_eq!(e.send("GET", &path, &[("Origin", origin)], b"").status, 403, "{origin}");
        assert_eq!(e.send("PUT", &path, &[("Origin", origin)], change.as_bytes()).status, 403, "{origin}");
        assert_eq!(e.send("DELETE", &path, &[("Origin", origin)], b"").status, 403, "{origin}");
    }
    assert!(!file.exists(), "nothing was written");
    assert_eq!(e.send("GET", &path, &[], b"").status, 200);
}

#[test]
fn it_edits_the_file() {
    let (dir, video, file) = setup();
    let e = Editor::start(&video);
    let state = e.api("GET", "info", b"").json();
    assert_eq!(
        (&state["fileFound"], &state["scope"], &state["mediaName"]),
        (&json!(false), &json!("item"), &json!("Harbour Lights.mkv"))
    );
    assert!(state["probeSaid"].as_str().unwrap().contains("--ffprobe"), "{state}");

    let info = json!({
        "format": "wittyinfo", "version": 1, "scope": "show", "language": "en",
        "segments": [{"type": "intro", "start": 5, "end": 9, "label": "Theme"}],
        "absent": ["recap"],
        "scenes": [{"title": "Arrival", "start": 0}],
        "filters": [{"category": "language", "start": 1, "end": 2, "action": "mute"}],
        "metadata": {"title": "Harbour Lights"}, "playback": {"subtitleMode": "off"}, "notes": "n"
    });
    let saved = e.put(&info);
    assert_eq!(saved.status, 200, "{}", String::from_utf8_lossy(&saved.body));
    let x = Info::parse(&fs::read(&file).unwrap()).unwrap();
    // What the file is for isn't the page's to change.
    assert_eq!((x.scope(), x.text("notes")), ("item", "n"));
    assert_eq!(x.object("authorship").unwrap()["tool"]["name"], "wittyinfo");

    // A mistake is refused with where it is, and the file stays as it was.
    let before = fs::read(&file).unwrap();
    let bad = e.put(&json!({"segments": [{"type": "intro", "start": 9, "end": 1}]}));
    assert_eq!(bad.status, 400);
    assert_eq!(bad.json()["problems"][0]["where"], "segments[0].end");
    assert_eq!(e.api("PUT", "info", b"not json").status, 400);
    assert_eq!(fs::read(&file).unwrap(), before);

    // Pictures.
    assert_eq!(e.api("PUT", "images/poster", &png()).status, 200);
    let two = e.api("PUT", "images/poster?add=1", &png()).json();
    assert_eq!(two["info"]["artwork"]["poster"], json!(["images/poster.png", "images/poster-2.png"]));
    let first = e.api("PUT", "images/poster?first=images%2Fposter-2.png", b"").json();
    assert_eq!(first["info"]["artwork"]["poster"][0], "images/poster-2.png");
    let shown = e.api("GET", "files/images/poster.png", b"");
    assert!(shown.head.contains("content-type: image/png"));
    assert_eq!(shown.body, png());
    assert_eq!(e.api("GET", "files/manifest.json", b"").status, 404);
    assert_eq!(e.api("GET", "files/images/..%2F..%2FHarbour%20Lights.mkv", b"").status, 404);
    assert_eq!(e.api("DELETE", "images/poster?name=images%2Fposter.png", b"").status, 200);
    assert_eq!(e.api("PUT", "images/poster", b"not a picture").status, 400);
    assert_eq!(e.api("PUT", "images/statue", &png()).status, 400);

    // Subtitles.
    let subs =
        e.api("PUT", "subtitles/en.forced.1.srt?language=en&forced=1", b"1\n00:00:01,000 --> 00:00:02,000\nHello\n");
    assert_eq!(
        subs.json()["info"]["subtitles"][0],
        json!({"file": "subtitles/en.forced.1.srt", "language": "en", "forced": true})
    );
    assert_eq!(e.api("PUT", "subtitles/x.exe", b"x").status, 400);
    assert_eq!(e.api("DELETE", "subtitles/en.forced.1.srt", b"").json()["info"]["subtitles"], Value::Null);

    // The video, in parts.
    let part = e.send("GET", &format!("/{}/api/media", e.key), &[("Range", "bytes=2-5")], b"");
    assert_eq!((part.status, part.body.as_slice()), (206, &b"2345"[..]));
    let asked = e.send("HEAD", &format!("/{}/api/media", e.key), &[], b"");
    assert_eq!((asked.status, asked.body.len()), (200, 0));
    assert!(asked.head.contains("content-length: 10"), "{}", asked.head);

    // Export, import, remove.
    let export = e.api("GET", "export", b"");
    assert!(
        export.head.contains("content-disposition: attachment; filename=\"harbour lights.wittyinfo\""),
        "{}",
        export.head
    );
    Info::parse(&export.body).unwrap();
    let import = e.api("POST", "import", br#"{"format":"wittyinfo","version":1,"notes":"brought in"}"#);
    assert_eq!(import.json()["info"]["notes"], "brought in");
    assert_eq!(e.api("POST", "import", b"junk").status, 400);
    assert_eq!(e.api("POST", "import", br#"{"format":"wittyaudio","version":1}"#).status, 400);
    let gone = e.api("DELETE", "info", b"");
    assert_eq!(gone.json()["fileFound"], json!(false));
    assert!(!file.exists() && dir.path().join("Harbour Lights.wittyinfo.bak").exists());
}

#[test]
fn a_file_that_cant_be_read_is_kept_before_it_is_replaced() {
    let (dir, _video, file) = setup();
    fs::write(&file, b"someone's own notes").unwrap();
    // Named by the file: the video beside it is found.
    let e = Editor::start(&file);
    let state = e.api("GET", "info", b"").json();
    assert_eq!(state["mediaName"], "Harbour Lights.mkv");
    assert!(state["fileError"].as_str().unwrap().contains("not a usable"));
    assert_eq!(e.put(&json!({"notes": "new"})).status, 200);
    assert_eq!(fs::read(dir.path().join("Harbour Lights.wittyinfo.bak")).unwrap(), b"someone's own notes");
}

#[test]
fn a_request_too_large_is_refused() {
    let (_dir, video, file) = setup();
    let e = Editor::start(&video);
    assert_eq!(e.api("PUT", "info", &vec![b' '; (1 << 20) + 2000]).status, 413);
    assert_eq!(e.api("PUT", "subtitles/a.srt", &vec![b'a'; (2 << 20) + 1]).status, 413);
    assert!(!file.exists());
}

#[test]
fn a_season_an_album_and_a_song() {
    let dir = tempfile::tempdir().unwrap();
    let season = dir.path().join("season02.wittyinfo");
    let e = Editor::start(&season);
    assert_eq!(e.put(&json!({"segments": [{"type": "intro", "start": 45, "end": 90}]})).status, 200);
    let x = Info::parse(&fs::read(&season).unwrap()).unwrap();
    assert_eq!((x.scope(), &x.manifest["season"]), ("season", &json!(2)));

    let album = dir.path().join("album.wittyaudio");
    let e = Editor::start(&album);
    assert_eq!(e.put(&json!({"audio": {"artists": ["The Tin Orchard"]}})).status, 200);
    assert_eq!(Info::parse(&fs::read(&album).unwrap()).unwrap().scope(), "album");

    let song = dir.path().join("Slow Tide.flac");
    fs::write(&song, b"x").unwrap();
    let e = Editor::start(&song);
    let lyrics = json!({"audio": {"lyrics": {"lines": [{"start": 1.5, "text": "First line"}]}}});
    assert_eq!(e.put(&lyrics).status, 200);
    let x = Info::parse(&fs::read(dir.path().join("Slow Tide.wittyaudio")).unwrap()).unwrap();
    assert_eq!((x.scope(), x.is_audio()), ("song", true));
}

#[test]
fn it_listens_on_the_port_asked_for() {
    let (_dir, video, _file) = setup();
    // A port that was free a moment ago.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port().to_string();
    let e = Editor::start_with(&video, &["--port", &port]);
    assert_eq!(e.host, format!("127.0.0.1:{port}"));
}
