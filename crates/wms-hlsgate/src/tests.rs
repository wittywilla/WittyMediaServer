// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The gate's tests: each is one of the Go server's `hlsgate_test.go` and `guide_security_test.go`,
//! in snake_case, with the tests of the address checks they rely on beside the code they test.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use http::{Response, StatusCode, header};
use http_body_util::{BodyExt, Full};
use url::Url;

use crate::names::{Kind, MAX_GATE_NAMES};
use crate::testutil::{TestServer, bytes, first_gate_line, get, get_with, serve, text, ts_data};
use crate::*;

type Why = Arc<Mutex<String>>;

fn why_of(w: &Why) -> String {
    w.lock().unwrap().clone()
}

async fn test_gate(addr: &str, home: bool) -> (HlsGate, Why) {
    let why = Why::default();
    let w = why.clone();
    let g = HlsGate::start(
        addr,
        &["-i".to_owned(), addr.to_owned()],
        GateOptions::new(home, move |s| *w.lock().unwrap() = s.to_owned()),
    )
    .await
    .expect("gate");
    (g, why)
}

fn base(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn allowed(r: Result<Rewrite, GateError>) -> String {
    match r.expect("no error") {
        Rewrite::Allowed(b) => String::from_utf8(b).unwrap(),
        Rewrite::Refused(why) => panic!("refused: {why}"),
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| (*x).to_owned()).collect()
}

#[tokio::test]
async fn gate_rewrites_every_address() {
    let (g, _) = test_gate("http://upstream.invalid/live/master.m3u8", true).await;
    let base = base("http://upstream.invalid/live/master.m3u8");
    let input = r#"#EXTM3U
#EXT-X-VERSION:6
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",NAME="English, main",URI="audio/en.m3u8"
#EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=1,URI="http://elsewhere.invalid/iframe.m3u8"
#EXT-X-SESSION-DATA:DATA-ID="x",URI="http://elsewhere.invalid/data.json"
#EXT-X-STREAM-INF:BANDWIDTH=1000,AUDIO="a"
low/index.m3u8?t=1
#EXT-X-STREAM-INF:BANDWIDTH=2000
https://cdn.invalid/high.m3u8
"#;
    let out = allowed(g.rewrite(&base, input.as_bytes()));
    assert!(!out.contains("invalid") && !out.contains("elsewhere"), "an address got through:\n{out}");
    assert!(out.contains(r#"NAME="English, main""#), "a quoted comma was lost:\n{out}");
    let seen: HashMap<String, bool> =
        g.shared.names().names.values().map(|a| (a.addr.clone(), a.kind == Kind::Playlist)).collect();
    for want in [
        "http://upstream.invalid/live/audio/en.m3u8",
        "http://upstream.invalid/live/low/index.m3u8?t=1",
        "https://cdn.invalid/high.m3u8",
    ] {
        assert!(seen.get(want).copied().unwrap_or(false), "{want} isn't a playlist at the gate: {seen:?}");
    }

    let media = r#"#EXTM3U
#EXT-X-TARGETDURATION:6
#EXT-X-MAP:URI="init.bin",BYTERANGE="100@0"
#EXT-X-KEY:METHOD=NONE
#EXTINF:6,
seg1.m4s
#EXT-X-PART:DURATION=1,URI="part.m4s"
#EXT-X-SOMETHING-NEW:Uri = "http://elsewhere.invalid/x"
#EXT-X-BYTERANGE:100@200
#EXTINF:6,
../seg2
"#;
    let out = allowed(g.rewrite(&base, media.as_bytes()));
    assert!(
        out.contains("#EXT-X-KEY:METHOD=NONE\n")
            && out.contains("#EXT-X-BYTERANGE:100@200\n")
            && out.contains(r#"BYTERANGE="100@0""#),
        "a tag was lost:\n{out}"
    );
    assert!(
        !out.contains("part.m4s") && !out.contains("#EXT-X-PART") && !out.contains("elsewhere"),
        "a tag naming an address got through:\n{out}"
    );
    assert!(out.contains(".mp4\"") && out.contains(".m4s\n"), "FFmpeg goes by these endings:\n{out}");
}

/// Each of these is a key, however it is dressed up.
#[tokio::test]
async fn gate_refuses_every_kind_of_key() {
    let (g, _) = test_gate("http://upstream.invalid/l.m3u8", true).await;
    let base = base("http://upstream.invalid/l.m3u8");
    for l in [
        r#"#EXT-X-KEY:METHOD=AES-128,URI="key""#,
        r#"#EXT-X-KEY:METHOD=SAMPLE-AES,URI="key""#,
        r#"#EXT-X-KEY:METHOD=SAMPLE-AES-CTR,KEYFORMAT="com.widevine",URI="key""#,
        r#"#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES,URI="key""#,
        // Words that looked like no key to a search of the line.
        r#"#EXT-X-KEY:METHOD=AES-128,URI="key",IV="METHOD=NONE""#,
        r#"#EXT-X-KEY:URI="METHOD=NONE",METHOD=AES-128"#,
        r#"#EXT-X-KEY:METHOD=NONE,METHOD=AES-128,URI="key""#,
        r#"#EXT-X-KEY:URI="key""#,
        "#EXT-X-KEY:",
        "  #EXT-X-KEY:METHOD=AES-128,URI=\"key\"  ",
    ] {
        let r = g.rewrite(&base, format!("#EXTM3U\n{l}\n#EXTINF:1,\nseg.ts\n").as_bytes());
        assert!(matches!(r, Ok(Rewrite::Refused(_))), "{l}: {r:?}");
    }
    for l in ["#EXT-X-KEY:METHOD=NONE", r#"#EXT-X-KEY:METHOD="NONE""#] {
        let r = g.rewrite(&base, format!("#EXTM3U\n{l}\n").as_bytes());
        assert!(matches!(r, Ok(Rewrite::Allowed(_))), "{l}: {r:?}");
    }
}

/// A playlist can't send FFmpeg to a file, or to anything else that isn't the web.
#[tokio::test]
async fn gate_refuses_other_kinds_of_address() {
    let (g, _) = test_gate("http://upstream.invalid/l.m3u8", true).await;
    let base = base("http://upstream.invalid/l.m3u8");
    for r in [
        "file:///etc/passwd",
        "concat:a|b",
        "data:text/plain,x",
        "ftp://h/x",
        "http://",
        "crypto+http://h/x",
        "pipe:0",
        "lavfi:testsrc",
        "file:///c:/x",
    ] {
        for pl in [
            format!("#EXTM3U\n#EXTINF:1,\n{r}\n"),
            format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\n{r}\n"),
            format!("#EXTM3U\n#EXT-X-MAP:URI=\"{r}\"\n"),
        ] {
            let out = g.rewrite(&base, pl.as_bytes());
            assert!(out.is_err(), "{pl:?}: {out:?}");
        }
    }
}

/// The stream's address and login are the gate's business, not on FFmpeg's command line.
#[tokio::test]
async fn gate_takes_the_stream_off_the_command_line() {
    let addr = "https://user:secret@tv.invalid/live.m3u8?key=hunter2";
    let input = s(&[
        "-protocol_whitelist",
        "http,https,tcp,tls",
        "-reconnect",
        "1",
        "-user_agent",
        "Box/1",
        "-headers",
        "Cookie: id=1\r\nX-Token: abc\r\n",
        "-i",
        addr,
    ]);
    let g = HlsGate::start(addr, &input, GateOptions::new(true, |_| {})).await.unwrap();
    let args = g.args(&input).join(" ");
    for bad in ["secret", "hunter2", "Cookie", "X-Token", "Box/1", "https", "tls", "tv.invalid"] {
        assert!(!args.contains(bad), "{bad:?} is on the command line: {args}");
    }
    assert!(
        args.contains("-protocol_whitelist http,tcp ")
            && args.contains("-reconnect 1")
            && args.ends_with(&format!("-i {}", g.entry_url())),
        "{args}"
    );
    assert_eq!(g.shared.ua, "Box/1");
    assert_eq!(g.shared.headers.get("Cookie").unwrap(), "id=1");
    assert_eq!(g.shared.headers.get("X-Token").unwrap(), "abc");
}

#[tokio::test]
async fn gate_passes_what_the_server_wants() {
    let ua = Arc::new(Mutex::new(String::new()));
    let cookie = Arc::new(Mutex::new(String::new()));
    let range = Arc::new(Mutex::new(String::new()));
    let (u, c, r) = (ua.clone(), cookie.clone(), range.clone());
    let header_of = |p: &http::request::Parts, k: header::HeaderName| {
        p.headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_owned()
    };
    let srv = serve(move |p| {
        if p.uri.path() == "/live.m3u8" {
            *u.lock().unwrap() = header_of(p, header::USER_AGENT);
            *c.lock().unwrap() = header_of(p, header::COOKIE);
            return text("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\nseg.ts\n");
        }
        *r.lock().unwrap() = header_of(p, header::RANGE);
        let mut res = bytes(b"abc".to_vec());
        *res.status_mut() = StatusCode::PARTIAL_CONTENT;
        res.headers_mut().insert(header::CONTENT_RANGE, "bytes 2-4/10".parse().unwrap());
        res
    })
    .await;
    let addr = format!("{}/live.m3u8", srv.url);
    let input = s(&["-user_agent", "Box/1", "-headers", "Cookie: id=1\r\n", "-i", &addr]);
    let g = HlsGate::start(&addr, &input, GateOptions::new(true, |_| {})).await.unwrap();
    let got = get(&g.entry_url()).await;
    assert!(got.code == 200 && got.text().contains(&g.shared.secret), "{} {}", got.code, got.text());
    assert_eq!(*ua.lock().unwrap(), "Box/1");
    assert_eq!(*cookie.lock().unwrap(), "id=1");
    let seg = first_gate_line(&got.text());
    let res = get_with(&seg, &[("Range", "bytes=2-4")]).await;
    assert_eq!(res.code, 206);
    assert_eq!(res.body, b"abc");
    assert_eq!(res.headers.get(header::CONTENT_RANGE).unwrap(), "bytes 2-4/10");
    assert_eq!(*range.lock().unwrap(), "bytes=2-4");
}

#[tokio::test]
async fn gate_needs_its_secret() {
    let asked = Arc::new(AtomicUsize::new(0));
    let a = asked.clone();
    let srv = serve(move |_| {
        a.fetch_add(1, Ordering::SeqCst);
        text("")
    })
    .await;
    let (g, _) = test_gate(&format!("{}/a.ts", srv.url), true).await;
    let host = format!("http://{}", g.local_addr());
    let entry = g.shared.entry.clone();
    let secret = g.shared.secret.clone();
    for p in [
        "/".to_owned(),
        format!("/{entry}"),
        format!("/wrong/{entry}"),
        format!("/{secret}/none.ts"),
        format!("/{secret}/../{entry}"),
    ] {
        assert_eq!(get(&format!("{host}{p}")).await.code, 404, "{p}");
    }
    assert_eq!(asked.load(Ordering::SeqCst), 0, "the stream's server was asked");
}

/// A segment that turns out to be a playlist would have FFmpeg following its addresses by itself.
#[tokio::test]
async fn gate_refuses_a_playlist_dressed_as_a_segment() {
    for body in [
        "#EXTM3U\n#EXTINF:1,\nhttp://192.0.2.1/secret\n",
        "\u{feff}#EXTM3U\n",
        "ffconcat version 1.0\nfile /etc/passwd\n",
        "<MPD></MPD>",
        "<?xml version=\"1.0\"?>",
    ] {
        let srv = serve(move |_| text(body)).await;
        let (g, _) = test_gate(&format!("{}/live.m3u8", srv.url), true).await;
        let out = allowed(g.rewrite(&base(&format!("{}/live.m3u8", srv.url)), b"#EXTM3U\n#EXTINF:1,\nseg.ts\n"));
        let seg = first_gate_line(&out);
        let got = get(&seg).await;
        assert!(got.code == 502 && got.body.is_empty(), "{body:?}: {} {:?}", got.code, got.text());
    }
}

/// The first look saw a video file. A second look at the same address can't turn into an encrypted
/// playlist that FFmpeg alone reads.
#[tokio::test]
async fn gate_stream_that_turns_into_a_key() {
    let srv = serve(|_| text("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:1,\ns.ts\n")).await;
    let (g, why) = test_gate(&format!("{}/film.mp4", srv.url), true).await;
    let got = get(&g.entry_url()).await;
    assert!(
        got.code == 403 && !got.text().contains("EXT-X-KEY") && why_of(&why).contains("encrypted"),
        "{} {:?} {:?}",
        got.code,
        got.text(),
        why_of(&why)
    );
    assert_eq!(get(&g.entry_url()).await.code, 403, "refused is refused from then on");
}

#[tokio::test]
async fn gate_refuses_a_scrambled_segment() {
    let srv = serve(|_| bytes(ts_data(200, true))).await;
    let (g, why) = test_gate(&format!("{}/s.ts", srv.url), true).await;
    assert_eq!(get(&g.entry_url()).await.code, 403);
    assert_eq!(why_of(&why), SCRAMBLED_REASON);
    let clear = serve(|_| bytes(ts_data(200, false))).await;
    let (g, why) = test_gate(&format!("{}/s.ts", clear.url), true).await;
    let got = get(&g.entry_url()).await;
    assert!(
        got.code == 200 && got.body.len() == 200 * 188 && why_of(&why).is_empty(),
        "{} {} {:?}",
        got.code,
        got.body.len(),
        why_of(&why)
    );
}

/// A playlist from the internet can't use the gate to reach this machine or the home network,
/// by address, by name, or by a redirect.
#[tokio::test]
async fn gate_from_the_internet_stays_there() {
    let secret = Arc::new(AtomicUsize::new(0));
    let n = secret.clone();
    let home: TestServer = serve(move |_| {
        n.fetch_add(1, Ordering::SeqCst);
        text("")
    })
    .await;
    for addr in [
        format!("{}/a.ts", home.url),
        format!("http://localhost:{}/a.ts", home.port),
        format!("http://[::ffff:127.0.0.1]:{}/a.ts", home.port),
    ] {
        let (g, _) = test_gate(&addr, false).await;
        assert_eq!(get(&g.entry_url()).await.code, 502, "{addr}");
    }
    // A redirect from a public-looking address can't lead home either: the client checks every connection.
    assert_eq!(secret.load(Ordering::SeqCst), 0, "reached the home server");
    assert_eq!(
        NetClient::new(Reach::Internet).reach(),
        Reach::Internet,
        "a stream from the internet has to use the internet-only client"
    );
}

/// Even a stream at home can't ask a cloud host's metadata service.
#[tokio::test]
async fn gate_at_home_refuses_link_local() {
    let req =
        UpstreamRequest { url: base("http://169.254.169.254/latest/meta-data/"), headers: http::HeaderMap::new() };
    let Err(err) = NetClient::new(Reach::Home).get(req).await else { panic!("it connected") };
    assert!(err.to_string().contains("refusing"), "{err}");
    assert!(!err.to_string().contains("169.254"), "an address is in the message: {err}");
}

/// Addresses a playlist makes up can't grow memory for ever, and playlists are never forgotten.
#[tokio::test]
async fn gate_remembers_a_bounded_number() {
    let (g, _) = test_gate("http://upstream.invalid/l.m3u8", true).await;
    let base = base("http://upstream.invalid/l.m3u8");
    let mut b = String::from("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nvariant.m3u8\n");
    for i in 0..MAX_GATE_NAMES * 2 {
        b.push_str(&format!("#EXTINF:1,\nseg{i}.ts\n"));
    }
    allowed(g.rewrite(&base, b.as_bytes()));
    let names = g.shared.names();
    assert!(
        names.names.len() <= MAX_GATE_NAMES && names.by_addr.len() <= MAX_GATE_NAMES,
        "{} {}",
        names.names.len(),
        names.by_addr.len()
    );
    assert!(names.lookup(&g.shared.entry).is_some(), "the entry was forgotten");
    let n = names.by_addr.get("http://upstream.invalid/variant.m3u8").expect("a playlist was forgotten");
    assert_eq!(names.names[n].kind, Kind::Playlist, "a playlist was forgotten");
}

/// What a stream's server may be asked, by the fake the tests put in place of the internet-only client.
struct InternetOnly {
    hosts: HashMap<String, String>,
    other: AtomicUsize,
}

impl Upstream for InternetOnly {
    fn get(&self, request: UpstreamRequest) -> BoxFuture<'_, Result<UpstreamResponse, UpstreamError>> {
        Box::pin(async move {
            let key = format!("{}{}", request.url.host_str().unwrap_or(""), request.url.path());
            let Some(body) = self.hosts.get(&key) else {
                self.other.fetch_add(1, Ordering::SeqCst);
                return Err(UpstreamError::new("refusing to connect"));
            };
            Ok(UpstreamResponse {
                status: StatusCode::OK,
                headers: http::HeaderMap::new(),
                url: request.url,
                body: Full::new(bytes::Bytes::from(body.clone())).map_err(|never| match never {}).boxed_unsync(),
            })
        })
    }
}

/// The stream itself: a playlist, its variants and its segments, all through that same client, and
/// a segment on the home network is refused.
#[tokio::test]
async fn internet_stream_through_the_gate() {
    let hosts = HashMap::from([
        (
            "stream.example/live.m3u8".to_owned(),
            "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\nhttp://192.168.1.1/admin.ts\n#EXTINF:6,\nseg.ts\n"
                .to_owned(),
        ),
        ("stream.example/seg.ts".to_owned(), "\x47".repeat(188 * 4)),
    ]);
    let fake = Arc::new(InternetOnly { hosts, other: AtomicUsize::new(0) });
    let addr = "https://stream.example/live.m3u8";
    let g =
        HlsGate::start(addr, &s(&["-i", addr]), GateOptions::new(false, |_| {}).upstream(fake.clone())).await.unwrap();
    let got = get(&g.entry_url()).await;
    assert!(got.code == 200 && !got.text().contains("192.168"), "{} {}", got.code, got.text());
    let mut codes = Vec::new();
    for l in got.text().lines().filter(|l| l.starts_with("http://")) {
        codes.push(get(l.trim()).await.code);
    }
    assert_eq!(codes, [502, 200]);
    assert_eq!(fake.other.load(Ordering::SeqCst), 1, "asked for elsewhere");
}

fn dash_stream(input: &[String]) -> StreamInput<'_> {
    StreamInput { input, has_reader: false, verified: true, has_recheck: false }
}

/// A DASH manifest names its own addresses, and FFmpeg goes to them by itself, past the gate.
#[test]
fn internet_playlist_cant_use_dash() {
    let input = s(&["-i", "https://stream.example/live.mpd"]);
    let st = dash_stream(&input);
    let gated = gate_input(&st);
    assert!(gated.is_none(), "a DASH manifest is not for the gate");
    let err = check_playable(false, gated.is_some(), st.has_reader).expect_err("it opened");
    assert!(!err.to_string().contains("192.168"), "{err}");
}

/// At home, the same manifest is the owner's business.
#[test]
fn dash_at_home_still_opens() {
    let input = s(&["-i", "http://stream.example/live.mpd"]);
    let st = dash_stream(&input);
    let gated = gate_input(&st);
    assert!(gated.is_none());
    check_playable(true, gated.is_some(), st.has_reader).expect("it opens");
}

#[test]
fn gate_input_finds_http_streams_only() {
    let hls = s(&["-protocol_whitelist", "http,tcp", "-i", "https://tv.invalid/live.m3u8"]);
    let plain = StreamInput { input: &hls, has_reader: false, verified: false, has_recheck: false };
    assert_eq!(gate_input(&plain).as_deref(), Some("https://tv.invalid/live.m3u8"));
    let rechecked = StreamInput { verified: true, has_recheck: true, ..plain };
    assert!(gate_input(&rechecked).is_some());
    assert!(gate_input(&StreamInput { has_reader: true, ..plain }).is_none());
    for other in [s(&["-i", "udp://239.0.0.1:1234"]), s(&["-i", "not a url"]), s(&["-i"]), s(&["-f", "lavfi"])] {
        assert!(gate_input(&StreamInput { input: &other, ..plain }).is_none(), "{other:?}");
    }
    // Reader-less streams a tuner left alone still reach the gate from the internet.
    check_playable(false, true, false).expect("gated");
    check_playable(false, false, true).expect("read by the server");
}

#[test]
fn headers_are_read_a_line_at_a_time() {
    let h = parse_ffmpeg_headers("Cookie: id=1\r\nX-Token: abc\r\n: nothing\r\nbroken\r\nCookie: two\r\n");
    assert_eq!(h.get_all("cookie").iter().count(), 2);
    assert_eq!(h.get("x-token").unwrap(), "abc");
    assert_eq!(h.len(), 3);
}

#[test]
fn attributes_keep_quoted_commas_and_words_that_look_like_attributes() {
    let a = parse_hls_attrs(r#"TYPE=AUDIO,NAME="English, main",IV="METHOD=NONE",flag,URI="x"#);
    let keys: Vec<_> = a.iter().map(|a| a.key.as_str()).collect();
    assert_eq!(keys, ["TYPE", "NAME", "IV", "FLAG", "URI"]);
    assert_eq!(a[1].value, "English, main");
    assert_eq!(a[1].raw, r#"NAME="English, main""#);
    assert_eq!(a[2].value, "METHOD=NONE");
    assert_eq!(a[4].value, "x", "an open quote runs to the end");
    assert_eq!(hls_key_protection(r#"#EXT-X-KEY:METHOD=AES-128,URI="k""#), Some("its HLS playlist is encrypted"));
    assert_eq!(hls_key_protection(r#"#EXT-X-KEY:METHOD=SAMPLE-AES,URI="k""#), Some("its HLS playlist uses DRM"));
    assert_eq!(hls_key_protection("#EXT-X-KEY:METHOD=NONE"), None);
}

/// The whole point, with the real FFmpeg: it is reading a live stream when a key appears. It never
/// asks for the key, and the stream is refused as soon as FFmpeg next reads the playlist.
#[tokio::test]
async fn ffmpeg_never_sees_a_key_that_comes_later() {
    use tokio::process::Command;
    let Ok(bin) = which_ffmpeg() else { return };
    let dir = std::env::temp_dir().join(format!("wms-hlsgate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let seg_file = dir.join("seg.ts");
    let made = Command::new(&bin)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=s=64x64:r=5:d=1",
            "-c:v",
            "mpeg2video",
            "-f",
            "mpegts",
        ])
        .arg(&seg_file)
        .output()
        .await;
    let segment = match made {
        Ok(o) if o.status.success() => std::fs::read(&seg_file).unwrap(),
        _ => return, // can't make a segment
    };
    let key_asked = Arc::new(AtomicUsize::new(0));
    let segments = Arc::new(AtomicUsize::new(0));
    let locked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let started = Instant::now();
    let (k, sg, lk) = (key_asked.clone(), segments.clone(), locked.clone());
    let srv = serve(move |p| {
        let path = p.uri.path();
        if path == "/live.m3u8" {
            let seq = started.elapsed().as_secs();
            let mut out = format!("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:{seq}\n");
            if lk.load(Ordering::SeqCst) {
                out.push_str("#EXT-X-KEY:METHOD=AES-128,URI=\"/key\"\n");
            }
            for i in 0..3 {
                out.push_str(&format!("#EXTINF:1,\nseg{}.ts\n", seq + i));
            }
            return text(&out);
        }
        if path == "/key" {
            k.fetch_add(1, Ordering::SeqCst);
            return bytes(vec![0; 16]);
        }
        if path.ends_with(".ts") {
            sg.fetch_add(1, Ordering::SeqCst);
            return bytes(segment.clone());
        }
        let mut r = text("");
        *r.status_mut() = StatusCode::NOT_FOUND;
        r
    })
    .await;
    let addr = format!("{}/live.m3u8", srv.url);
    let input = s(&["-protocol_whitelist", "http,https,tcp,tls", "-i", &addr]);
    let refused_at = Arc::new(Mutex::new(None::<Instant>));
    let r = refused_at.clone();
    let g = HlsGate::start(&addr, &input, GateOptions::new(true, move |_| *r.lock().unwrap() = Some(Instant::now())))
        .await
        .unwrap();
    let gated = g.args(&input);
    assert!(!gated.join(" ").contains(&srv.url), "FFmpeg was given the stream's own address: {gated:?}");
    let mut child = Command::new(&bin)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin"])
        .args(&gated)
        .args(["-map", "0", "-c", "copy", "-f", "null", "-"])
        .kill_on_drop(true)
        .spawn()
        .expect("ffmpeg starts");
    let deadline = Instant::now() + Duration::from_secs(15);
    while segments.load(Ordering::SeqCst) < 2 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(segments.load(Ordering::SeqCst) >= 2, "FFmpeg isn't reading through the gate");
    locked.store(true, Ordering::SeqCst);
    let at = Instant::now();
    let deadline = at + Duration::from_secs(8);
    while refused_at.lock().unwrap().is_none() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(g.is_refused(), "the stream was never refused");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(key_asked.load(Ordering::SeqCst), 0, "FFmpeg asked for the key");
    let _ = child.kill().await;
    let _ = std::fs::remove_dir_all(&dir);
}

fn which_ffmpeg() -> Result<std::path::PathBuf, ()> {
    let path = std::env::var_os("PATH").ok_or(())?;
    std::env::split_paths(&path).map(|d| d.join("ffmpeg")).find(|p| p.is_file()).ok_or(())
}

/// The Go fuzz target, run over its seeds and many changes of them: whatever comes out names only
/// the gate.
#[tokio::test]
async fn fuzz_gate_rewrite() {
    let seeds: [&[u8]; 6] = [
        b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\na.m3u8\n",
        b"#EXTM3U\n#EXT-X-MAP:URI=\"i.mp4\"\n#EXTINF:1,\ns.m4s\n",
        b"#EXT-X-MEDIA:URI=\"a\",NAME=\"b",
        b"#EXT-X-KEY:METHOD=AES-128,URI=\"k\",IV=\"METHOD=NONE\"\n",
        b"\xef\xbb\xbf#EXTM3U\r\n#EXTINF:1,\r\nhttp://h/s.ts\r\n",
        b"#EXT-X-MAP:=,=\"\",,URI",
    ];
    let (g, _) = test_gate("http://upstream.invalid/l.m3u8", true).await;
    let base = base("http://upstream.invalid/l.m3u8");
    let prefix = g.url("");
    let check = |input: &[u8]| {
        let Ok(Rewrite::Allowed(out)) = g.rewrite(&base, input) else { return };
        let out = String::from_utf8(out).unwrap();
        // Whatever comes out names only the gate: no line FFmpeg would read as an address, and no
        // tag holding one, can point anywhere else.
        for l in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if !l.starts_with('#') {
                assert!(l.starts_with(&prefix), "line {l:?} of {out:?}");
                continue;
            }
            assert!(!(l.starts_with("#EXT-X-KEY:") && l != "#EXT-X-KEY:METHOD=NONE"), "key {l:?} from {input:?}");
            let (tag, rest) = l.split_once(':').unwrap_or((l, ""));
            match tag {
                "#EXT-X-MAP" | "#EXT-X-MEDIA" => {
                    for a in parse_hls_attrs(rest) {
                        assert!(a.key != "URI" || a.value.starts_with(&prefix), "uri {:?} in {l:?}", a.value);
                    }
                }
                "#EXT-X-KEY" | "#EXT-X-STREAM-INF" => {}
                _ => assert!(keeps_tag(l), "a tag got through: {l:?}"),
            }
        }
    };
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let alphabet = b"#:=,\"\n\r EXT-KMAPIDUR.ts/h";
    for seed in seeds {
        check(seed);
        for cut in 0..=seed.len() {
            check(&seed[..cut]);
        }
        for _ in 0..3000 {
            let mut v = seed.to_vec();
            for _ in 0..=(next() % 4) {
                let at = (next() as usize) % (v.len() + 1);
                match next() % 3 {
                    0 if at < v.len() => v[at] = alphabet[(next() as usize) % alphabet.len()],
                    1 => v.insert(at, alphabet[(next() as usize) % alphabet.len()]),
                    _ if at < v.len() => {
                        v.remove(at);
                    }
                    _ => {}
                }
            }
            check(&v);
        }
    }
}

#[tokio::test]
async fn dropping_the_gate_ends_it() {
    let (g, _) = test_gate("http://upstream.invalid/l.m3u8", true).await;
    let addr = g.local_addr();
    drop(g);
    tokio::time::sleep(Duration::from_millis(100)).await;
    // Windows tries for two seconds before it says that nobody is there.
    let res = tokio::time::timeout(Duration::from_secs(10), tokio::net::TcpStream::connect(addr)).await;
    assert!(matches!(res, Ok(Err(_))), "the gate still listens: {res:?}");
    let _ = Response::<()>::new(());
}

/// A server whose answer begins as a playlist and never ends.
struct Endless;

impl crate::Upstream for Endless {
    fn get(
        &self,
        request: crate::UpstreamRequest,
    ) -> crate::BoxFuture<'_, Result<crate::UpstreamResponse, crate::UpstreamError>> {
        use futures_util::StreamExt as _;
        use http_body_util::{BodyExt as _, StreamBody};
        let first = hyper::body::Frame::data(bytes::Bytes::from_static(b"#EXTM3U\n#EXTINF:4,\nseg.ts\n"));
        let frames =
            futures_util::stream::iter([Ok::<_, std::io::Error>(first)]).chain(futures_util::stream::pending());
        Box::pin(async move {
            Ok(crate::UpstreamResponse {
                status: http::StatusCode::OK,
                headers: http::HeaderMap::new(),
                url: request.url,
                body: StreamBody::new(frames).boxed_unsync(),
            })
        })
    }
}

#[tokio::test]
async fn a_playlist_that_never_ends_is_given_up() {
    let addr = "http://upstream.invalid/live.m3u8";
    let options = GateOptions::new(true, |_| {})
        .upstream(std::sync::Arc::new(Endless))
        .answer_time(std::time::Duration::from_millis(200));
    let g = HlsGate::start(addr, &["-i".to_owned(), addr.to_owned()], options).await.expect("gate");
    let entry = g.args(&["-i".to_owned(), addr.to_owned()]);
    let got = crate::testutil::get(entry.last().expect("an address")).await;
    assert_eq!(got.code, 504);
}
