// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Live streams made with a real FFmpeg, from pictures and tones it makes itself.

#![allow(clippy::unwrap_used)]

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::{oneshot, watch},
};
use wms_live::*;
use wms_media::{Locate, Tools};
use wms_play::hls::{Input, SoftwareSelector};

/// Whether this FFmpeg has a part. The one in our packages has them all; one a system brings may not.
fn has(t: &Tools, kind: &str, name: &str) -> bool {
    let out = std::process::Command::new(&t.ffmpeg).args(["-hide_banner", kind]).output().unwrap();
    let has = String::from_utf8_lossy(&out.stdout).lines().any(|l| l.split_whitespace().nth(1) == Some(name));
    if !has {
        eprintln!("this FFmpeg has no {name}: skipped");
    }
    has
}

async fn tools() -> Option<Tools> {
    let t = Tools::locate(Locate::from_env()).await.ok();
    if t.is_none() {
        // Where these tests are the point of the run, their being skipped is a failure.
        assert!(std::env::var_os("WMS_REQUIRE_FFMPEG").is_none(), "no FFmpeg here");
        eprintln!("skipped: no FFmpeg here");
    }
    t
}

async fn make(t: &Tools, args: &str, to: &Path) {
    let o = tokio::process::Command::new(&t.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(args.split(' '))
        // With `/`, as FFmpeg looks for that to put what belongs to a manifest beside it.
        .arg(if cfg!(windows) { to.to_str().unwrap().replace('\\', "/").into() } else { to.as_os_str().to_owned() })
        .output()
        .await
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

const H264: &str = "-c:v libx264 -preset ultrafast -pix_fmt yuv420p -g 25 -bf 0";

fn engine(t: &Tools, dir: &Path, most: usize, idle: Duration) -> Engine {
    Engine::new(Config {
        tools: t.clone(),
        root: dir.join("transcode"),
        selector: Arc::new(SoftwareSelector),
        small: Arc::new(|| true),
        most,
        idle,
        room: std::sync::Arc::new(|_| Some(Box::new(()))),
    })
}

fn start(e: &Engine, id: &str, origin: Origin) -> oneshot::Receiver<End> {
    let (tx, rx) = oneshot::channel();
    let on_end = Box::new(move |why| {
        let _ = tx.send(why);
    });
    let shape = Shape::default();
    assert!(e.start(Start { id: id.into(), origin, window: 600.0, shape, low_power: true, place: None, on_end }));
    rx
}

async fn within<T>(what: &str, f: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), f).await.unwrap_or_else(|_| panic!("{what} took too long"))
}

struct List(Vec<Piece>);

impl Pieces for List {
    fn piece(&self, n: usize) -> Fut<'_, Option<Piece>> {
        Box::pin(async move { self.0.get(n).cloned() })
    }

    fn length(&self, n: usize) -> Option<f64> {
        self.0.get(n).map(|p| p.length)
    }
}

/// A list whose second piece is never found.
struct Hangs(List);

impl Pieces for Hangs {
    fn piece(&self, n: usize) -> Fut<'_, Option<Piece>> {
        if n == 1 { Box::pin(std::future::pending()) } else { self.0.piece(n) }
    }

    fn length(&self, n: usize) -> Option<f64> {
        self.0.length(n)
    }
}

/// Copies a playlist and its files to a folder and gives what ffprobe says of it, played from end to end.
async fn played(t: &Tools, live: &Live, to: &Path) -> (String, String) {
    let text = live.playlist().await.unwrap();
    std::fs::create_dir_all(to).unwrap();
    for l in text.lines() {
        let name = l.strip_prefix("#EXT-X-MAP:URI=\"").map(|l| l.trim_end_matches('"')).unwrap_or(l);
        if !name.starts_with('#') {
            std::fs::copy(live.file(name).unwrap_or_else(|| panic!("no {name}")), to.join(name)).unwrap();
        }
    }
    std::fs::write(to.join("i.m3u8"), &text).unwrap();
    let o = tokio::process::Command::new(&t.ffmpeg)
        .args(["-hide_banner", "-nostdin", "-allowed_extensions", "ALL", "-i"])
        .arg(to.join("i.m3u8"))
        .args(["-map", "0:v", "-map", "0:a", "-f", "null", "-"])
        .output()
        .await
        .unwrap();
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "{said}\n{text}");
    (text, said)
}

/// The segments of a run as one file.
fn join(live: &Live, list: &str, run: usize, to: &Path) -> PathBuf {
    let mut b = std::fs::read(live.file(&format!("r{run}.mp4")).unwrap()).unwrap();
    for name in list.lines().filter(|l| l.starts_with(&format!("r{run}-"))) {
        b.extend(std::fs::read(live.file(name).unwrap()).unwrap());
    }
    let p = to.join(format!("run{run}.mp4"));
    std::fs::write(&p, b).unwrap();
    p
}

/// When the first packet of a file's picture (`v`) or sound (`a`) starts, and the last ends.
async fn span(t: &Tools, file: &Path, kind: &str) -> (f64, f64) {
    let o = tokio::process::Command::new(&t.ffprobe)
        .args(["-v", "error", "-select_streams", kind, "-show_entries", "packet=pts_time,duration_time"])
        .args(["-of", "csv=p=0", "-ignore_editlist", "1"])
        .arg(file)
        .output()
        .await
        .unwrap();
    let said = String::from_utf8_lossy(&o.stdout).into_owned();
    let mut all = (f64::MAX, f64::MIN);
    for l in said.lines() {
        let mut n = l.split(',').filter_map(|n| n.parse::<f64>().ok());
        let (Some(at), Some(long)) = (n.next(), n.next()) else { continue };
        all = (all.0.min(at), all.1.max(at + long));
    }
    assert!(all.0 < all.1, "no {kind} packets: {said}");
    all
}

fn seconds(list: &str) -> f64 {
    let of = |l: &str| l.strip_prefix("#EXTINF:")?.trim_end_matches(',').parse::<f64>().ok();
    list.lines().filter_map(of).sum()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_playout_plays_its_pieces_one_after_another() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    let file = |n: &str| dir.path().join(n);
    let (whole, silent, picture) = (file("whole.mp4"), file("silent.mkv"), file("still.png"));
    let both = "-f lavfi -i testsrc=s=320x180:r=25:d=6 -f lavfi -i sine=d=6";
    make(&t, &format!("{both} {H264} -c:a aac"), &whole).await;
    make(&t, "-f lavfi -i testsrc=s=256x144:r=25:d=6 -c:v mpeg4", &silent).await;
    make(&t, "-f lavfi -i color=c=red:s=640x360 -frames:v 1", &picture).await;
    let of = |p: &PathBuf, start: f64| What::File {
        input: Input::file(wms_guard::check(p, None).unwrap()),
        start,
        deinterlace: false,
        aspect: None,
        over: Default::default(),
    };
    let gone = file("gone.mkv");
    std::fs::write(&gone, "not a film").unwrap();
    let pieces = vec![
        Piece { what: of(&whole, 0.0), length: 4.0, squeeze: None },
        Piece { what: What::Still(picture), length: 3.0, squeeze: None },
        // Two seconds are left of it, for a place of three.
        Piece { what: of(&silent, 4.0), length: 3.0, squeeze: None },
        Piece { what: of(&gone, 0.0), length: 2.0, squeeze: None },
        Piece { what: What::Nothing, length: 2.0, squeeze: None },
    ];
    let e = engine(&t, dir.path(), 1, Duration::from_secs(30));
    let end = start(&e, "clip-a", Origin::Playout(Arc::new(List(pieces))));
    let live = e.get("clip-a").unwrap();
    assert!(
        !e.start(Start {
            id: "clip-b".into(),
            origin: Origin::Playout(Arc::new(List(vec![]))),
            window: 60.0,
            shape: Shape::default(),
            low_power: false,
            place: None,
            on_end: Box::new(|_| {}),
        }),
        "one at a time here"
    );
    let first = within("the first segment", live.playlist()).await.unwrap();
    assert!(first.contains("#EXT-X-MAP:URI=\"r0.mp4\"") && first.contains("r0-0.m4s"), "{first}");
    assert_eq!(within("the end", end).await.unwrap(), End::Done);
    let (list, _) = played(&t, &live, &dir.path().join("out")).await;
    assert!(list.ends_with("#EXT-X-ENDLIST\n"), "{list}");
    assert!((seconds(&list) - 14.0).abs() < 1.0, "the schedule's length: {list}");
    assert!(list.matches("#EXT-X-DISCONTINUITY\n").count() >= 4, "{list}");
    // Sound and picture begin and end together in every run, so a join never moves one from the other.
    // A run that made nothing, such as the file that can't be played, isn't in the list.
    let runs: Vec<usize> = list
        .lines()
        .filter_map(|l| l.strip_prefix("#EXT-X-MAP:URI=\"r")?.strip_suffix(".mp4\"")?.parse().ok())
        .collect();
    assert!(runs.len() >= 5, "{list}");
    for run in runs {
        let joined = join(&live, &list, run, dir.path());
        let ((v0, v1), (a0, a1)) = (span(&t, &joined, "v").await, span(&t, &joined, "a").await);
        // Each run starts where the one before it ended, on the stream's own clock.
        let before = seconds(list.split_once(&format!("r{run}-")).unwrap().0.rsplit_once("#EXTINF:").unwrap().0);
        assert!((v0 - before).abs() < 0.25, "run {run} starts at {v0}, not {before}");
        assert!((v0 - a0).abs() < 0.15 && (v1 - a1).abs() < 0.25, "run {run}: {v0}-{v1} and {a0}-{a1}");
    }
    let folder = dir.path().join("transcode/clip-a-r1");
    assert!(folder.is_dir());
    e.stop("clip-a").await;
    assert!(e.get("clip-a").is_none());
    within("the folder to go", async {
        while folder.exists() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_look_up_that_hangs_does_not_hold_a_channel() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    let dark = |length| Piece { what: What::Nothing, length, squeeze: None };
    let e = engine(&t, dir.path(), 4, Duration::from_secs(60));
    let pieces = Hangs(List(vec![dark(2.0), dark(3.0), dark(2.0)]));
    let end = start(&e, "clip-g", Origin::Playout(Arc::new(pieces)));
    let live = e.get("clip-g").unwrap();
    assert_eq!(within("the end", end).await.unwrap(), End::Done);
    let list = live.playlist().await.unwrap();
    // The hung one's place passes, dark, and the one after it plays.
    assert!((seconds(&list) - 7.0).abs() < 1.0, "{list}");
}

/// A file read as a tuner would send it: in small pieces, over and over, about four times as fast as it plays.
struct Tuner {
    bytes: Bytes,
    opened: AtomicUsize,
    /// How often it can be opened.
    most: usize,
}

impl Open for Tuner {
    fn open(&self) -> Fut<'_, Result<Bytestream, End>> {
        Box::pin(async {
            if self.opened.fetch_add(1, Ordering::SeqCst) >= self.most {
                return Err(End::Unreachable);
            }
            let b = self.bytes.clone();
            Ok(Box::pin(futures_util::stream::unfold(b, |mut b| async move {
                if b.is_empty() {
                    return None;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
                let piece = b.split_to(b.len().min(7 * 188 + 5));
                Some((Ok(piece), b))
            })) as Bytestream)
        })
    }
}

async fn broadcast(t: &Tools, dir: &Path, seconds: u32, video: &str) -> Bytes {
    let p = dir.join("air.ts");
    let src = format!("-f lavfi -i testsrc=s=640x360:r=25:d={seconds} -f lavfi -i sine=d={seconds}");
    make(t, &format!("{src} {video} -c:a mp2 -f mpegts"), &p).await;
    std::fs::read(p).unwrap().into()
}

fn tuner(bytes: Bytes, most: usize) -> Arc<Tuner> {
    Arc::new(Tuner { bytes, opened: AtomicUsize::new(0), most })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tuners_stream_is_copied_until_less_is_asked_for() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    let air = broadcast(&t, dir.path(), 60, H264).await;
    let e = engine(&t, dir.path(), 4, Duration::from_secs(60));
    let end = start(&e, "clip-t", Origin::Transport(tuner(air, 1)));
    let live = e.get("clip-t").unwrap();
    within("the first segment", live.playlist()).await.unwrap();
    let making = live.making();
    assert_eq!((making.encoder.as_str(), making.running, making.gpu_encode), ("copy", true, false));
    assert!(e.change("clip-t", Shape { max_height: Some(180), ..Shape::default() }));
    let list = within("the smaller picture", async {
        loop {
            let l = live.playlist().await.unwrap();
            if l.contains("r1-1.m4s") {
                return l;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    assert!(!list.contains("ENDLIST"));
    let making = live.making();
    assert!(making.running && making.encoder.contains("264"), "the encoder it changed to: {making:?}");
    let height = async |run: &str, seg: &str| {
        let joined = dir.path().join(format!("{run}.mp4"));
        let mut b = std::fs::read(live.file(&format!("{run}.mp4")).unwrap()).unwrap();
        b.extend(std::fs::read(live.file(seg).unwrap()).unwrap());
        std::fs::write(&joined, b).unwrap();
        let info = t.probe(&joined).await.unwrap();
        let has_sound = info.streams.iter().any(|s| s.codec == "aac");
        assert!(has_sound, "{info:?}");
        info.streams.iter().find_map(|s| s.video.as_ref()).unwrap().height
    };
    assert_eq!(height("r0", "r0-0.m4s").await, 360, "as it was sent");
    assert_eq!(height("r1", "r1-0.m4s").await, 180);
    e.stop("clip-t").await;
    assert_eq!(within("the end", end).await.unwrap(), End::Stopped);
    assert!(!e.change("clip-t", Shape::default()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tuners_hdr_picture_is_made_an_ordinary_one() {
    let Some(t) = tools().await else { return };
    if !has(&t, "-filters", "zscale") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let hdr = "-vf setparams=color_primaries=bt2020:color_trc=arib-std-b67:colorspace=bt2020nc \
               -c:v libx265 -preset ultrafast -pix_fmt yuv420p10le -x265-params log-level=none:keyint=25";
    let air = broadcast(&t, dir.path(), 20, &hdr.split_whitespace().collect::<Vec<_>>().join(" ")).await;
    let e = engine(&t, dir.path(), 4, Duration::from_secs(60));
    let _end = start(&e, "clip-d", Origin::Transport(tuner(air, 1)));
    let live = e.get("clip-d").unwrap();
    let list = within("the first segment", live.playlist()).await.unwrap();
    let info = t.probe(&join(&live, &list, 0, dir.path())).await.unwrap();
    let v = info.streams.iter().find_map(|s| s.video.as_ref()).unwrap();
    assert_eq!((v.pixel_format.as_deref(), v.color_transfer.as_deref()), (Some("yuv420p"), Some("bt709")), "{info:?}");
    e.stop("clip-d").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scrambled_stream_ends_and_a_lost_one_is_opened_again() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    let air = broadcast(&t, dir.path(), 4, "-c:v mpeg2video").await;
    let mut locked = air.to_vec();
    for p in locked.as_chunks_mut::<188>().0.iter_mut().skip(400) {
        p[3] |= 0x80;
    }
    let e = engine(&t, dir.path(), 4, Duration::from_secs(60));
    let end = start(&e, "clip-s", Origin::Transport(tuner(locked.into(), 9)));
    assert_eq!(within("the refusal", end).await.unwrap(), End::Encrypted);

    let lost = tuner(air, 2);
    let end = start(&e, "clip-l", Origin::Transport(lost.clone()));
    let live = e.get("clip-l").unwrap();
    let list = within("two runs", async {
        loop {
            let l = live.playlist().await.unwrap_or_default();
            if l.contains("r1-0.m4s") {
                return l;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    assert!(list.contains("#EXT-X-DISCONTINUITY\n#EXT-X-MAP:URI=\"r1.mp4\""), "{list}");
    assert_eq!(within("giving up", end).await.unwrap(), End::Unreachable);
    assert!(lost.opened.load(Ordering::SeqCst) > 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_nobody_watches_stops() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    let e = engine(&t, dir.path(), 4, Duration::from_secs(2));
    let night = vec![Piece { what: What::Nothing, length: 3600.0, squeeze: None }];
    let end = start(&e, "clip-n", Origin::Playout(Arc::new(List(night))));
    assert_eq!(within("the end", end).await.unwrap(), End::Stopped);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_is_what_came() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    let air = broadcast(&t, dir.path(), 3, "-c:v mpeg2video").await;
    let to = RecordTo { path: dir.path().join("rec.ts"), append: false };
    let (_go, stop) = watch::channel(false);
    let origin = |most| Origin::Transport(tuner(air.clone(), most));
    // Sent once and then gone: what came is kept, and it is given up after five tries.
    assert_eq!(record(&t, origin(1), &to, stop.clone()).await, End::Unreachable);
    assert_eq!(std::fs::read(&to.path).unwrap(), air);
    assert_eq!(record(&t, origin(1), &to, stop.clone()).await, End::Disk, "never over a file that is there");
    let nowhere = RecordTo { path: dir.path().join("no/such/rec.ts"), append: false };
    assert_eq!(record(&t, origin(1), &nowhere, stop).await, End::Disk);
}

/// How many packets of a transport stream say that it broke there.
fn breaks(file: &Path) -> usize {
    let all = std::fs::read(file).unwrap();
    all.as_chunks::<188>()
        .0
        .iter()
        .filter(|p| p[0] == 0x47 && p[3] & 0x30 == 0x20 && p[4] == 183 && p[5] & 0x80 != 0)
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_whose_source_drops_goes_on_in_the_same_file() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    let air = broadcast(&t, dir.path(), 3, "-c:v mpeg2video").await;
    let to = RecordTo { path: dir.path().join("rec.ts"), append: false };
    let (_go, stop) = watch::channel(false);
    let source = tuner(air.clone(), 2);
    assert_eq!(record(&t, Origin::Transport(source.clone()), &to, stop.clone()).await, End::Unreachable);
    assert!(source.opened.load(Ordering::SeqCst) >= 5, "tried again until five failures in a row");
    assert!(std::fs::metadata(&to.path).unwrap().len() >= 2 * air.len() as u64);
    let marked = breaks(&to.path);
    assert!(marked > 0, "the break is marked");

    // Going on with a file that is there is a break too.
    let more = RecordTo { append: true, ..to.clone() };
    assert_eq!(record(&t, Origin::Transport(tuner(air, 1)), &more, stop).await, End::Unreachable);
    assert!(breaks(&to.path) > marked);
}

/// A small web server: each path's answer, as it is now.
/// The files of a site, by path.
type Files = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

async fn site(files: Files) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut c, _)) = l.accept().await {
            let files = files.clone();
            tokio::spawn(async move {
                let mut b = [0; 4096];
                let n = c.read(&mut b).await.unwrap_or(0);
                let ask = String::from_utf8_lossy(&b[..n]).into_owned();
                let path = ask.split(' ').nth(1).unwrap_or("").to_owned();
                let body = files.lock().unwrap().iter().find(|(p, _)| *p == path).map(|(_, b)| b.clone());
                let (status, body) = body.map_or(("404 Not Found", vec![]), |b| ("200 OK", b));
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = c.write_all(head.as_bytes()).await;
                let _ = c.write_all(&body).await;
            });
        }
    });
    at
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_is_played_by_what_it_answers() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    let air = broadcast(&t, dir.path(), 6, H264).await.to_vec();
    let list = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\nair.ts\n#EXT-X-ENDLIST\n";
    let locked = list.replace("#EXTINF", "#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF");
    let files = [
        ("/l.m3u8", list.as_bytes().to_vec()),
        ("/locked.m3u8", locked.into_bytes()),
        ("/air.ts", air.clone()),
        ("/page", vec![b'x'; 900]),
    ];
    let at = site(Arc::new(Mutex::new(files.into_iter().map(|(p, b)| (p.into(), b)).collect()))).await;
    let open = async |path: &str| open_address(format!("{at}{path}").parse().unwrap(), true).await;
    assert!(matches!(open("/air.ts").await, Ok(Origin::Transport(_))));
    assert!(matches!(open("/page").await, Err(End::Refused)));
    assert!(matches!(open("/none").await, Err(End::Unreachable)));
    let far = open_address(format!("{at}/air.ts").parse().unwrap(), false).await;
    assert!(matches!(far, Err(End::Unreachable)), "an address from the internet doesn't lead home");

    let e = engine(&t, dir.path(), 4, Duration::from_secs(60));
    let _end = start(&e, "clip-h", open("/l.m3u8").await.unwrap());
    let live = e.get("clip-h").unwrap();
    let l = within("the first segment", live.playlist()).await.unwrap();
    assert!(l.contains("r0-0.m4s"), "{l}");
    e.stop("clip-h").await;
    let end = start(&e, "clip-k", open("/locked.m3u8").await.unwrap());
    assert_eq!(within("the refusal", end).await.unwrap(), End::Encrypted);

    let (_go, stop) = watch::channel(false);
    let to = RecordTo { path: dir.path().join("net.ts"), append: false };
    assert_eq!(record(&t, open("/l.m3u8").await.unwrap(), &to, stop.clone()).await, End::Done);
    assert!(std::fs::metadata(&to.path).unwrap().len() > 100_000);
    let to = RecordTo { path: dir.path().join("locked.ts"), append: false };
    assert_eq!(record(&t, open("/locked.m3u8").await.unwrap(), &to, stop).await, End::Encrypted);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dash_manifest_is_played_at_home_alone() {
    let Some(t) = tools().await else { return };
    if !has(&t, "-demuxers", "dash") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let made = dir.path().join("dash");
    std::fs::create_dir(&made).unwrap();
    let src = "-f lavfi -i testsrc=s=320x180:r=25:d=8 -f lavfi -i sine=d=8";
    make(&t, &format!("{src} {H264} -c:a aac -f dash"), &made.join("m.mpd")).await;
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(&made)
        .unwrap()
        .map(|f| f.unwrap())
        .map(|f| (format!("/{}", f.file_name().to_string_lossy()), std::fs::read(f.path()).unwrap()))
        .collect();
    let plain = files.iter().find(|(p, _)| p == "/m.mpd").map(|(_, b)| String::from_utf8(b.clone()).unwrap()).unwrap();
    let held = plain.replacen("<Representation", "<ContentProtection schemeIdUri=\"x\"/><Representation", 1);
    files.push(("/held.mpd".into(), held.into_bytes()));
    let at = site(Arc::new(Mutex::new(files))).await;
    let open = async |path: &str| open_address(format!("{at}{path}").parse().unwrap(), true).await;
    assert!(matches!(open("/held.mpd").await, Err(End::Encrypted)));

    let e = engine(&t, dir.path(), 4, Duration::from_secs(60));
    let _end = start(&e, "clip-m", open("/m.mpd").await.unwrap());
    let live = e.get("clip-m").unwrap();
    let l = within("the first segment", live.playlist()).await.unwrap();
    assert!(l.contains("r0-0.m4s"), "{l}");
    e.stop("clip-m").await;

    let (_go, stop) = watch::channel(false);
    let to = RecordTo { path: dir.path().join("dash.ts"), append: false };
    assert_eq!(record(&t, open("/m.mpd").await.unwrap(), &to, stop).await, End::Done);
    assert!(std::fs::metadata(&to.path).unwrap().len() > 50_000);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_station_is_sound_alone() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("air.ts");
    make(&t, "-f lavfi -i sine=d=30 -c:a mp2 -f mpegts", &p).await;
    let e = engine(&t, dir.path(), 4, Duration::from_secs(60));
    let _end = start(&e, "clip-r", Origin::Transport(tuner(std::fs::read(&p).unwrap().into(), 1)));
    let live = e.get("clip-r").unwrap();
    let list = within("the first segment", live.playlist()).await.unwrap();
    assert_eq!(live.making().encoder, "copy", "nothing is converted but the sound");
    let info = t.probe(&join(&live, &list, 0, dir.path())).await.unwrap();
    assert_eq!(info.streams.iter().map(|s| s.codec.as_str()).collect::<Vec<_>>(), ["aac"], "{info:?}");
    e.stop("clip-r").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_gets_a_dark_frame_while_a_source_is_away() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    let air = broadcast(&t, dir.path(), 6, H264).await;
    let e = engine(&t, dir.path(), 4, Duration::from_secs(60));
    // It opens once, and never again.
    let end = start(&e, "clip-w", Origin::Transport(tuner(air, 1)));
    let live = e.get("clip-w").unwrap();
    let list = within("the dark frame", async {
        loop {
            let l = live.playlist().await.unwrap_or_default();
            if l.matches("#EXT-X-DISCONTINUITY\n").count() > 0 {
                return l;
            }
            assert!(live.ended().is_none(), "it gave up before: {l}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    assert!(!list.contains("ENDLIST"), "{list}");
    assert_eq!(within("giving up", end).await.unwrap(), End::Unreachable);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_taken_for_small_changes_over_at_once() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    let air = broadcast(&t, dir.path(), 60, "-c:v mpeg2video").await;
    let small = Arc::new(AtomicBool::new(false));
    let is = small.clone();
    let e = Engine::new(Config {
        tools: t.clone(),
        root: dir.path().join("transcode"),
        selector: Arc::new(SoftwareSelector),
        small: Arc::new(move || is.load(Ordering::SeqCst)),
        most: 4,
        idle: Duration::from_secs(60),
        room: std::sync::Arc::new(|_| Some(Box::new(()))),
    });
    let _end = start(&e, "clip-p", Origin::Transport(tuner(air, 1)));
    let live = e.get("clip-p").unwrap();
    within("the first segment", live.playlist()).await.unwrap();
    small.store(true, Ordering::SeqCst);
    e.retune();
    within("the run made the new way", async {
        while !live.playlist().await.unwrap().contains("r1-") {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    e.stop("clip-p").await;
}
