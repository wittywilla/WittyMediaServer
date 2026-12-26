// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The updater against a fake GitHub on 127.0.0.1. Nothing here reaches the internet.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use ed25519_dalek::SigningKey;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

use crate::{
    Fetcher, Phase, Updater,
    extract::tests::make_tar_gz,
    installer::InstallerPhase,
    layout::MARKER,
    release::{GhRelease, Platform, archive_name, sums_name},
    updater::Method,
    verify::{sha256_hex, sign},
    version::{Channel, channel_of},
    withdrawn,
};

const LINUX: Platform = Platform { os: "linux", arch: "amd64" };

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Reply {
    fn ok(body: Vec<u8>) -> Reply {
        Reply { status: 200, headers: vec![], body }
    }
}

type Route = Arc<dyn Fn(&str) -> Reply + Send + Sync>;

/// A one-purpose HTTP server: every request is a GET, answered by `route(path)`.
struct Fake {
    base: String,
    hits: Arc<AtomicUsize>,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

impl Fake {
    async fn start(route: impl Fn(&str, &HashMap<String, Vec<u8>>) -> Reply + Send + Sync + 'static) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("address"));
        let hits = Arc::new(AtomicUsize::new(0));
        let files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
        let (h, f) = (hits.clone(), files.clone());
        let route: Route = Arc::new(move |path| route(path, &f.lock().expect("lock")));
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { break };
                let (route, hits) = (route.clone(), h.clone());
                tokio::spawn(async move {
                    let mut buffer = vec![0u8; 8192];
                    let n = socket.read(&mut buffer).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
                    let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    hits.fetch_add(1, Ordering::SeqCst);
                    let reply = route(&path);
                    let mut head = format!(
                        "HTTP/1.1 {} X\r\ncontent-length: {}\r\nconnection: close\r\n",
                        reply.status,
                        reply.body.len()
                    );
                    for (k, v) in &reply.headers {
                        head.push_str(&format!("{k}: {v}\r\n"));
                    }
                    head.push_str("\r\n");
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(&reply.body).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        Fake { base, hits, files }
    }

    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }

    fn put(&self, path: &str, body: Vec<u8>) {
        self.files.lock().expect("lock").insert(path.to_owned(), body);
    }
}

/// The routes every test shares: `/repos/<repo>/releases` answers `feed`, and `/dl/<name>` the files.
fn routes(feed: Arc<Mutex<String>>) -> impl Fn(&str, &HashMap<String, Vec<u8>>) -> Reply + Send + Sync + 'static {
    move |path, files| {
        if path.contains("/releases?") {
            return Reply::ok(feed.lock().expect("lock").clone().into_bytes());
        }
        match files.get(path) {
            Some(body) => Reply::ok(body.clone()),
            None => Reply { status: 404, headers: vec![], body: vec![] },
        }
    }
}

fn key() -> SigningKey {
    SigningKey::from_bytes(&[11u8; 32])
}

fn asset(base: &str, name: &str, size: usize) -> serde_json::Value {
    serde_json::json!({"name": name, "size": size, "browser_download_url": format!("{base}/dl/{name}")})
}

/// A release of the server with a package, a checksum list and its signature, all served by `fake`.
fn publish(fake: &Fake, version: &str, files: &[(&str, &[u8], u32)], signer: &SigningKey) -> serde_json::Value {
    let dir = tempfile::tempdir().expect("folder");
    let archive = dir.path().join("a.tar.gz");
    make_tar_gz(&archive, files, &[]);
    publish_archive(fake, version, &std::fs::read(&archive).expect("archive"), signer, None)
}

fn publish_archive(
    fake: &Fake,
    version: &str,
    bytes: &[u8],
    signer: &SigningKey,
    signed_for: Option<&[u8]>,
) -> serde_json::Value {
    let name = archive_name(version, LINUX);
    let sums = format!("{}  {name}\n", sha256_hex(signed_for.unwrap_or(bytes))).into_bytes();
    fake.put(&format!("/dl/{name}"), bytes.to_vec());
    fake.put(&format!("/dl/{}", sums_name(version)), sums.clone());
    fake.put(&format!("/dl/{}.sig", sums_name(version)), sign(signer, &sums));
    serde_json::json!({
        "tag_name": tag(version), "name": format!("Version {version}"), "body": "notes", "html_url": format!("{}/r", fake.base),
        "draft": false, "prerelease": version.contains('-'), "published_at": "2026-12-01T10:00:00Z",
        "assets": [asset(&fake.base, &name, bytes.len()), asset(&fake.base, &sums_name(version), sums.len()),
                   asset(&fake.base, &format!("{}.sig", sums_name(version)), 90)]
    })
}

/// The tag a version is published under.
fn tag(version: &str) -> String {
    let start = if channel_of(version).in_progress() { "build-" } else { "v" };
    format!("{start}{version}")
}

/// A fake GitHub, and the list of releases it answers, which a test fills in once it knows the address.
async fn github() -> (Fake, Arc<Mutex<String>>) {
    let feed = Arc::new(Mutex::new("[]".to_owned()));
    (Fake::start(routes(feed.clone())).await, feed)
}

fn set_feed(feed: &Arc<Mutex<String>>, items: Vec<serde_json::Value>) {
    *feed.lock().expect("lock") = serde_json::Value::Array(items).to_string();
}

fn updater(fake: &Fake, current: &str, dir: &Path, protect: &[PathBuf]) -> Updater {
    let fetcher = Fetcher::for_development("test", &fake.base).expect("fetcher");
    Updater::new(current, dir, protect, fetcher)
        .with_platform(LINUX)
        .with_container(false)
        .with_extra_key(key().verifying_key())
        .with_restart_delay(Duration::ZERO)
}

/// The server program's file name on this system, as the updater looks for it.
const SERVER: &str = if cfg!(windows) { "wittymediaserver.exe" } else { "wittymediaserver" };
/// The same, inside a release package.
const P_SERVER: &str = if cfg!(windows) { "p/bin/wittymediaserver.exe" } else { "p/bin/wittymediaserver" };

/// A program folder as the release package makes one.
fn install_dir(root: &Path, kind: &str) -> PathBuf {
    let dir = root.join("program");
    std::fs::create_dir_all(dir.join("bin")).expect("bin");
    std::fs::write(dir.join("bin").join(SERVER), "old").expect("exe");
    std::fs::write(dir.join(MARKER), format!(r#"{{"product":"WittyMediaServer","kind":"{kind}"}}"#)).expect("marker");
    dir
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..400 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("never happened: {what}");
}

const NEW: &[(&str, &[u8], u32)] =
    &[(P_SERVER, b"new", 0o755), ("p/docs/new.txt", b"n", 0o644), ("p/data/evil.db", b"x", 0o644)];

#[tokio::test]
async fn a_newer_release_is_found_and_the_answer_is_reused() {
    let (fake, feed) = github().await;
    set_feed(&feed, vec![publish(&fake, "0.9.0", NEW, &key()), publish(&fake, "0.10.0-alpha", NEW, &key())]);
    let dir = tempfile::tempdir().expect("folder");
    let up = updater(&fake, "0.9.5-alpha", &install_dir(dir.path(), "archive"), &[]);
    let latest = up.check(Duration::from_secs(3600)).await.latest.expect("an update");
    assert_eq!((latest.version.as_str(), latest.signed, latest.prerelease), ("0.10.0-alpha", true, true));
    assert_eq!(latest.published, Some(1_796_119_200_000));
    assert_eq!(fake.hits(), 1);
    up.check(Duration::from_secs(3600)).await;
    assert_eq!(fake.hits(), 1, "a check within 6 hours is reused");
    up.check_now().await;
    assert_eq!(fake.hits(), 2, "check now asks at once");
}

#[tokio::test]
async fn the_channel_decides_what_is_offered_and_nobody_steps_back() {
    let rel = |v: &str, pre: bool| serde_json::json!({"tag_name": tag(v), "prerelease": pre, "assets": [{"name": archive_name(v, LINUX), "browser_download_url": format!("http://127.0.0.1:1/{v}")}]});
    let list: Vec<crate::release::GhRelease> = serde_json::from_value(serde_json::json!([
        rel("0.9.5", false),
        rel("0.9.5-beta", true),
        rel("0.9.6-alpha", true),
        rel("nightly", true)
    ]))
    .expect("list");
    let pick = |current: &str| {
        crate::release::latest(&list, current, channel_of(current), LINUX, None, true).map(|r| r.version)
    };
    assert_eq!(pick("0.9.4-alpha").as_deref(), Some("0.9.6-alpha"));
    assert_eq!(pick("0.9.4-beta").as_deref(), Some("0.9.5"));
    assert_eq!(pick("0.9.4").as_deref(), Some("0.9.5"));
    assert_eq!(pick("0.9.5"), None);
    assert_eq!(pick("0.9.6-alpha"), None);
    let w = withdrawn::Withdrawals::parse(br#"{"module":"wittymediaserver","serial":1,"versions":[{"version":"0.9.5","severity":"broken","reason":"x"}]}"#).expect("list");
    assert_eq!(crate::release::latest(&list, "0.9.4", Channel::Stable, LINUX, Some(&w), true), None);
}

/// A made-up list with builds of every kind: each server is offered only what its own channel follows.
#[tokio::test]
async fn testing_and_nightly_servers_are_offered_only_their_own_builds() {
    let (fake, feed) = github().await;
    let made = |v: &str| publish(&fake, v, NEW, &key());
    let dir = tempfile::tempdir().expect("folder");
    let newest = |current: &'static str| {
        let up = updater(&fake, current, &install_dir(dir.path(), "archive"), &[]);
        async move { up.check_now().await.latest.map(|l| (l.version, l.title)) }
    };
    set_feed(
        &feed,
        ["2026.12.23-nightly.1", "2026.12.22-testing.2", "2026.12.22-testing.1", "0.10.0-alpha"].map(made).into(),
    );
    let version = |found: Option<(String, String)>| found.map(|(version, _)| version);
    assert_eq!(version(newest("2026.12.22-testing.1").await).as_deref(), Some("2026.12.22-testing.2"));
    assert_eq!(version(newest("2026.12.22-testing.2").await), None, "neither a nightly nor a release");
    assert_eq!(version(newest("2026.12.22-nightly.1").await).as_deref(), Some("2026.12.23-nightly.1"));
    assert_eq!(version(newest("0.9.5-alpha").await).as_deref(), Some("0.10.0-alpha"));
    assert_eq!(version(newest("0.10.0-alpha").await), None, "a date is not a newer release");
}

/// A server goes to the channel chosen for it, and never to something older: its database couldn't be opened there.
#[tokio::test]
async fn a_chosen_channel_is_followed_and_never_back_in_time() {
    let rel = |v: &str, day: &str| {
        serde_json::json!({"tag_name": tag(v), "published_at": format!("{day}T10:00:00Z"),
            "assets": [{"name": archive_name(v, LINUX), "browser_download_url": format!("http://127.0.0.1/{v}")}]})
    };
    let list = serde_json::json!([
        rel("2026.12.23-nightly.1", "2026-12-23"),
        rel("0.10.0-alpha", "2026-12-22"),
        rel("0.9.9", "2026-12-24"),
        rel("2026.12.21-testing.1", "2026-12-21"),
        rel("0.9.8-alpha", "2026-12-01"),
    ]);
    let list: Vec<GhRelease> = serde_json::from_value(list).expect("releases");
    let pick = |current: &str, follows| {
        crate::release::latest(&list, current, follows, LINUX, None, true).map(|r| r.version).unwrap_or_default()
    };
    assert_eq!(pick("2026.12.21-testing.1", Channel::Alpha), "0.10.0-alpha", "it came out later");
    assert_eq!(pick("2026.12.21-testing.1", Channel::Stable), "", "0.9.9 is later, and of an older line");
    assert_eq!(pick("2026.12.23-nightly.1", Channel::Alpha), "", "it came out before what runs");
    assert_eq!(pick("2026.12.23-nightly.1", Channel::Testing), "");
    assert_eq!(pick("2026.12.23-testing.4", Channel::Alpha), "", "one that isn't listed goes by its date");
    assert_eq!(pick("0.10.0-alpha", Channel::Nightly), "2026.12.23-nightly.1");
    assert_eq!(pick("0.10.0-alpha", Channel::Testing), "", "that one was before it");
    assert_eq!(pick("0.10.0-alpha", Channel::Stable), "", "never an older number");
    assert_eq!(pick("0.9.8-alpha", Channel::Stable), "0.9.9");
}

/// How the published Go servers read a tag: `latest` in internal/update/release.go, the same from 0.8.0 to 0.9.5, and
/// `parseVersion` of wittymodule 0.5.3 to 0.6.0. The three numbers it compares by, or nothing for a release it skips.
fn go_reads(tag: &str) -> Option<[u64; 3]> {
    let text = tag.strip_prefix('v').unwrap_or(tag).trim();
    let text = text.strip_prefix('v').unwrap_or(text);
    if !text.chars().all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c)) {
        return None;
    }
    let text = text.split('+').next()?;
    let (core, pre) = text.split_once('-').map_or((text, None), |(core, pre)| (core, Some(pre)));
    if pre.is_some_and(|p| p.split('.').any(str::is_empty)) {
        return None;
    }
    let numbers: Vec<u64> = core.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    numbers.try_into().ok()
}

/// A dated build isn't offered to everyone who still runs a Go server.
#[test]
fn the_go_servers_skip_a_dated_build_and_read_the_rest() {
    assert_eq!(go_reads("v2026.12.31-testing.1"), Some([2026, 12, 31]), "what would go wrong with a v");
    let list = ["2026.12.31-nightly.1", "2026.12.31-testing.12", "0.10.0-alpha", "0.9.5-alpha"].map(tag);
    let read: Vec<_> = list.iter().filter_map(|t| go_reads(t)).collect();
    assert_eq!(read, [[0, 10, 0], [0, 9, 5]]);
    assert_eq!(go_reads("withdrawals"), None);
}

/// A nightly is a testing build made again under its own date and number, and comes out after it: often after testing
/// builds that are ahead of it, whose database it couldn't open.
#[tokio::test]
async fn between_testing_and_nightly_the_later_code_wins_not_the_later_day() {
    let rel = |v: &str, day: &str| {
        serde_json::json!({"tag_name": tag(v), "published_at": format!("{day}T10:00:00Z"),
            "assets": [{"name": archive_name(v, LINUX), "browser_download_url": format!("http://127.0.0.1/{v}")}]})
    };
    let list = serde_json::json!([
        rel("2026.12.31-nightly.2", "2027-01-02"),
        rel("2026.12.31-testing.10", "2027-01-01"),
        rel("2026.12.31-testing.2", "2026-12-31"),
        rel("2026.12.31-testing.1", "2026-12-31"),
        rel("0.9.9-alpha", "2026-12-20"),
    ]);
    let list: Vec<GhRelease> = serde_json::from_value(list).expect("releases");
    let pick = |current: &str, follows| {
        crate::release::latest(&list, current, follows, LINUX, None, true).map(|r| r.version).unwrap_or_default()
    };
    assert_eq!(pick("2026.12.31-testing.1", Channel::Nightly), "2026.12.31-nightly.2");
    assert_eq!(pick("2026.12.31-testing.2", Channel::Nightly), "2026.12.31-nightly.2", "the same code, once tested");
    assert_eq!(pick("2026.12.31-testing.10", Channel::Nightly), "", "out later, and older");
    assert_eq!(pick("2026.12.31-testing.1", Channel::Testing), "2026.12.31-testing.10", "never by itself");
    assert_eq!(pick("2026.12.31-nightly.2", Channel::Nightly), "");
    assert_eq!(pick("2026.12.31-nightly.2", Channel::Testing), "2026.12.31-testing.10");
    assert_eq!(pick("2026.12.31-nightly.10", Channel::Testing), "", "the same code");
    // Someone on the last Go releases stays on alpha until they choose.
    assert_eq!(pick("0.9.5-alpha", Channel::Alpha), "0.9.9-alpha");
    assert_eq!(pick("0.9.5-alpha", Channel::Nightly), "2026.12.31-nightly.2");
}

#[tokio::test]
async fn choosing_a_channel_asks_again_and_forgets_what_was_found() {
    let (fake, feed) = github().await;
    let made = |v: &str| publish(&fake, v, NEW, &key());
    set_feed(&feed, vec![made("0.10.1-alpha"), made("0.10.0")]);
    let dir = tempfile::tempdir().expect("folder");
    let up = updater(&fake, "0.9.5-alpha", &install_dir(dir.path(), "archive"), &[]);
    assert_eq!((up.channel(), up.status().channel_chosen), (Channel::Alpha, false), "its own until someone chooses");
    let hour = Duration::from_secs(3600);
    assert_eq!(up.check(hour).await.latest.map(|l| l.version).as_deref(), Some("0.10.1-alpha"));
    up.follow(Some(Channel::Stable));
    let st = up.status();
    assert_eq!((st.channel, st.channel_chosen, st.latest), (Channel::Stable, true, None));
    assert!(up.apply().is_err(), "what was found before can't be installed");
    assert_eq!(up.check(hour).await.latest.map(|l| l.version).as_deref(), Some("0.10.0"));
    // Nothing changes, so nothing is asked.
    let asked = fake.hits();
    up.follow(Some(Channel::Stable));
    up.check(hour).await;
    assert_eq!(fake.hits(), asked);
    up.follow(None);
    assert_eq!((up.channel(), up.status().channel_chosen), (Channel::Alpha, false));
}

/// Many nightly builds don't hide a release, or the signed list of withdrawn versions, from the other channels.
#[tokio::test]
async fn a_release_behind_a_page_of_nightly_builds_is_found() {
    let pages: Arc<Mutex<Vec<Vec<serde_json::Value>>>> = Arc::default();
    let withdrawals: Arc<Mutex<Option<serde_json::Value>>> = Arc::default();
    let (given, list) = (pages.clone(), withdrawals.clone());
    let fake = Fake::start(move |path, files| {
        if let Some((_, page)) = path.split_once("&page=") {
            let n: usize = page.parse().expect("a page");
            let found = given.lock().expect("lock").get(n - 1).cloned().unwrap_or_default();
            return Reply::ok(serde_json::to_vec(&found).expect("json"));
        }
        if path.ends_with("/releases/tags/withdrawals") {
            let found = list.lock().expect("lock").clone();
            return found.map_or(Reply { status: 404, headers: vec![], body: vec![] }, |l| {
                Reply::ok(serde_json::to_vec(&l).expect("json"))
            });
        }
        files.get(path).map_or(Reply { status: 404, headers: vec![], body: vec![] }, |b| Reply::ok(b.clone()))
    })
    .await;
    let nightly = |day: usize| serde_json::json!({"tag_name": format!("build-2026.12.{day}-nightly.1"), "prerelease": true, "assets": []});
    let release = publish(&fake, "0.9.6", NEW, &key());
    *pages.lock().expect("lock") = vec![(1..=20).map(nightly).collect(), vec![release]];
    let dir = tempfile::tempdir().expect("folder");
    let up = updater(&fake, "0.9.5", &install_dir(dir.path(), "archive"), &[]);
    assert_eq!(up.check_now().await.latest.map(|l| l.version).as_deref(), Some("0.9.6"));
    let bytes = br#"{"module":"wittymediaserver","serial":1,"versions":[{"version":"0.9.6","severity":"broken","reason":"x"}]}"#;
    let name = withdrawn::list_asset();
    fake.put(&format!("/dl/{name}"), bytes.to_vec());
    fake.put(&format!("/dl/{name}.sig"), sign(&key(), bytes));
    *withdrawals.lock().expect("lock") = Some(serde_json::json!({"tag_name": "withdrawals", "assets": [
        asset(&fake.base, &name, bytes.len()), asset(&fake.base, &format!("{name}.sig"), 90)]}));
    assert_eq!(up.check_now().await.latest, None, "it was withdrawn");
}

#[tokio::test]
async fn a_rate_limited_answer_is_respected_until_the_time_it_gave() {
    let fake =
        Fake::start(|_, _| Reply { status: 429, headers: vec![("retry-after".into(), "600".into())], body: vec![] })
            .await;
    let dir = tempfile::tempdir().expect("folder");
    let up = updater(&fake, "0.9.0", dir.path(), &[]);
    let st = up.check_now().await;
    assert!(st.check_error.as_deref().is_some_and(|e| e.contains("limiting")), "{st:?}");
    assert_eq!(fake.hits(), 1);
    up.check_now().await;
    assert_eq!(fake.hits(), 1, "nothing is asked while GitHub says wait");
}

#[tokio::test]
async fn a_withdrawn_version_is_never_offered_and_the_list_only_goes_forward() {
    let list = |serial: u64, versions: &[&str]| {
        let v: Vec<_> = versions
            .iter()
            .map(|v| serde_json::json!({"version": v, "severity": "security", "reason": "broken"}))
            .collect();
        serde_json::to_vec(&serde_json::json!({"module": "wittymediaserver", "serial": serial, "versions": v}))
            .expect("json")
    };
    let (fake, feed) = github().await;
    let wd = |bytes: &[u8], signer: &SigningKey| {
        fake.put(&format!("/dl/{}", withdrawn::list_asset()), bytes.to_vec());
        fake.put(&format!("/dl/{}.sig", withdrawn::list_asset()), sign(signer, bytes));
        serde_json::json!({"tag_name": "withdrawals", "assets": [asset(&fake.base, &withdrawn::list_asset(), bytes.len()), asset(&fake.base, &format!("{}.sig", withdrawn::list_asset()), 90)]})
    };
    let dir = tempfile::tempdir().expect("folder");
    let kept = dir.path().join("update-withdrawn.json");
    let up = updater(&fake, "0.9.0", &install_dir(dir.path(), "archive"), &[]);
    up.load_withdrawals(&kept);
    let good = publish(&fake, "0.9.1", NEW, &key());
    let newer = publish(&fake, "0.9.2", NEW, &key());
    let other = SigningKey::from_bytes(&[12u8; 32]);
    let offered = |up: &Updater| {
        let up = up.clone();
        async move { up.check_now().await.latest.map(|l| l.version) }
    };
    // 0.9.2 is withdrawn: the newest that isn't is offered.
    set_feed(&feed, vec![wd(&list(2, &["0.9.2"]), &key()), newer.clone(), good.clone()]);
    assert_eq!(offered(&up).await.as_deref(), Some("0.9.1"));
    // An older list can't bring it back, and one signed by someone else is ignored.
    set_feed(&feed, vec![wd(&list(1, &[]), &key()), newer.clone(), good.clone()]);
    assert_eq!(offered(&up).await.as_deref(), Some("0.9.1"));
    set_feed(&feed, vec![wd(&list(9, &[]), &other), newer.clone(), good.clone()]);
    assert_eq!(offered(&up).await.as_deref(), Some("0.9.1"));
    // Hiding the list changes nothing either, and the list survives a restart.
    set_feed(&feed, vec![newer, good]);
    assert_eq!(offered(&up).await.as_deref(), Some("0.9.1"));
    let again = updater(&fake, "0.9.2", &install_dir(dir.path(), "archive"), &[]);
    again.load_withdrawals(&kept);
    assert_eq!(again.status().withdrawn.as_deref(), Some("broken"), "a server running a withdrawn version says so");
}

async fn run_update(fake: &Fake, up: &Updater) -> Phase {
    up.check_now().await;
    let _ = fake;
    up.apply().expect("starts");
    until("the update ends", || matches!(up.status().phase, Phase::Restarting | Phase::Failed)).await;
    up.status().phase
}

#[tokio::test]
async fn an_update_replaces_the_program_keeps_the_data_and_restarts() {
    let (fake, feed) = github().await;
    set_feed(&feed, vec![publish(&fake, "0.10.0", NEW, &key())]);
    let dir = tempfile::tempdir().expect("folder");
    let program = install_dir(dir.path(), "archive");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).expect("data");
    std::fs::write(data.join("server.db"), "mine").expect("db");
    let restarted = Arc::new(AtomicUsize::new(0));
    let r = restarted.clone();
    let up = updater(&fake, "0.9.0", &program, std::slice::from_ref(&data)).with_restart(move || {
        r.fetch_add(1, Ordering::SeqCst);
    });
    let st = up.check_now().await;
    assert!(st.can_apply && st.method == Some(Method::Apply), "{st:?}");
    assert_eq!(run_update(&fake, &up).await, Phase::Restarting);
    until("the restart", || restarted.load(Ordering::SeqCst) == 1).await;
    assert_eq!(std::fs::read_to_string(program.join("bin").join(SERVER)).expect("exe"), "new");
    assert_eq!(std::fs::read_to_string(program.join("bin").join(format!("{SERVER}.old"))).expect("old"), "old");
    assert!(program.join("docs/new.txt").exists());
    assert_eq!(std::fs::read_to_string(data.join("server.db")).expect("db"), "mine");
    assert!(!program.join("data").exists(), "a package never brings a data folder");
    // The next start clears what the update set aside.
    up.clean_up();
    assert!(!program.join("bin").join(format!("{SERVER}.old")).exists() && !program.join(crate::STAGE_DIR).exists());
}

#[tokio::test]
async fn a_bad_signature_a_bad_checksum_and_a_hostile_package_install_nothing() {
    let (fake, feed) = github().await;
    let dir = tempfile::tempdir().expect("folder");
    let program = install_dir(dir.path(), "archive");
    let up = updater(&fake, "0.9.0", &program, &[]).with_restart(|| {});
    let other = SigningKey::from_bytes(&[12u8; 32]);
    let package = |files: &[(&str, &[u8], u32)]| {
        let archive = dir.path().join("a.tar.gz");
        make_tar_gz(&archive, files, &[]);
        std::fs::read(archive).expect("bytes")
    };
    // Each case publishes its own files, which replace the last case's.
    for what in ["signature", "checksum", "unsafe", "no program"] {
        let item = match what {
            "signature" => publish(&fake, "0.10.0", NEW, &other),
            "checksum" => publish_archive(&fake, "0.10.0", &package(NEW), &key(), Some(b"something else")),
            "unsafe" => publish_archive(
                &fake,
                "0.10.0",
                &package(&[(P_SERVER, b"x", 0o755), ("p/../../escaped", b"x", 0o644)]),
                &key(),
                None,
            ),
            _ => publish_archive(&fake, "0.10.0", &package(&[("p/docs/a", b"x", 0o644)]), &key(), None),
        };
        set_feed(&feed, vec![item]);
        assert_eq!(run_update(&fake, &up).await, Phase::Failed, "{what}");
        let error = up.status().error.unwrap_or_default();
        assert!(!error.is_empty(), "{what}");
        assert_eq!(std::fs::read_to_string(program.join("bin").join(SERVER)).expect("exe"), "old", "{what}: {error}");
        assert!(!dir.path().join("escaped").exists() && !program.parent().expect("p").join("escaped").exists());
        if what == "signature" {
            assert!(error.contains("signature"), "{error}");
        }
        if what == "checksum" {
            assert!(error.contains("does not match its signed checksum"), "{error}");
        }
    }
}

#[tokio::test]
async fn a_copy_without_a_package_marker_cannot_update_itself() {
    let (fake, feed) = github().await;
    set_feed(&feed, vec![publish(&fake, "0.10.0", NEW, &key())]);
    let dir = tempfile::tempdir().expect("folder");
    let bare = dir.path().join("bare");
    std::fs::create_dir_all(bare.join("bin")).expect("bin");
    std::fs::write(bare.join("bin").join(SERVER), "x").expect("exe");
    let up = updater(&fake, "0.9.0", &bare, &[]).with_restart(|| {});
    let st = up.check_now().await;
    assert!(
        !st.can_apply && st.reason.as_deref().is_some_and(|r| r.contains("wasn't installed from a release package")),
        "{st:?}"
    );
    assert!(up.apply().is_err());
    // A copy whose program folder is also its data folder is refused too.
    let program = install_dir(dir.path(), "archive");
    let same = updater(&fake, "0.9.0", &program, std::slice::from_ref(&program)).with_restart(|| {});
    assert!(same.check_now().await.reason.is_some_and(|r| r.contains("also the data folder")));
}

#[tokio::test]
async fn packaged_copies_get_their_installer_downloaded_and_checked() {
    let (fake, feed) = github().await;
    let dir = tempfile::tempdir().expect("folder");
    let program = install_dir(dir.path(), "deb");
    let downloads = dir.path().join("downloads");
    let deb = b"deb bytes".to_vec();
    let name = "wittymediaserver-0.10.0-linux-amd64.deb";
    let mut release = publish(&fake, "0.10.0", NEW, &key());
    // The checksum list names the installer too.
    let sums = format!("{}  {}\n{}  {name}\n", sha256_hex(b"x"), archive_name("0.10.0", LINUX), sha256_hex(&deb));
    fake.put(&format!("/dl/{}", sums_name("0.10.0")), sums.clone().into_bytes());
    fake.put(&format!("/dl/{}.sig", sums_name("0.10.0")), sign(&key(), sums.as_bytes()));
    fake.put(&format!("/dl/{name}"), deb.clone());
    release["assets"].as_array_mut().expect("assets").push(asset(&fake.base, name, deb.len()));
    set_feed(&feed, vec![release]);
    std::fs::create_dir_all(&downloads).expect("downloads");
    std::fs::write(downloads.join("wittymediaserver-0.9.9-linux-amd64.deb"), "old").expect("old");
    std::fs::write(downloads.join("notes.txt"), "x").expect("other");
    let up = updater(&fake, "0.9.0", &program, &[]).with_restart(|| {}).with_download_dir(&downloads);
    let st = up.check_now().await;
    assert_eq!(st.method, Some(Method::Installer), "{st:?}");
    assert!(!st.can_apply && st.installer.as_ref().is_some_and(|i| i.name == name));
    up.fetch_installer().expect("starts");
    until("the installer is ready", || {
        matches!(up.status().installer.map(|i| i.phase), Some(InstallerPhase::Ready | InstallerPhase::Failed))
    })
    .await;
    let installer = up.status().installer.expect("installer");
    assert_eq!(installer.phase, InstallerPhase::Ready, "{installer:?}");
    assert!(installer.command.as_deref().is_some_and(|c| c.starts_with("sudo apt install ")));
    let (path, found) = up.installer_file().expect("kept");
    assert_eq!((found.as_str(), std::fs::read(&path).expect("file")), (name, deb));
    assert!(
        !downloads.join("notes.txt").exists() && !downloads.join("wittymediaserver-0.9.9-linux-amd64.deb").exists(),
        "only one installer is kept"
    );

    // At start, installers that are no longer newer than what runs go.
    let running = updater(&fake, "0.10.0", &program, &[]).with_download_dir(&downloads);
    std::fs::write(downloads.join("wittymediaserver-0.10.5-linux-amd64.deb"), "newer").expect("newer");
    running.clean_up();
    assert!(!path.exists() && downloads.join("wittymediaserver-0.10.5-linux-amd64.deb").exists());
}

#[tokio::test]
async fn a_bad_installer_checksum_is_refused_and_nothing_is_kept() {
    let (fake, feed) = github().await;
    let dir = tempfile::tempdir().expect("folder");
    let program = install_dir(dir.path(), "deb");
    let downloads = dir.path().join("downloads");
    let name = "wittymediaserver-0.10.0-linux-amd64.deb";
    let mut release = publish(&fake, "0.10.0", NEW, &key());
    let sums = format!("{}  {name}\n", sha256_hex(b"what was signed"));
    fake.put(&format!("/dl/{}", sums_name("0.10.0")), sums.clone().into_bytes());
    fake.put(&format!("/dl/{}.sig", sums_name("0.10.0")), sign(&key(), sums.as_bytes()));
    fake.put(&format!("/dl/{name}"), b"something else".to_vec());
    release["assets"].as_array_mut().expect("assets").push(asset(&fake.base, name, 14));
    set_feed(&feed, vec![release]);
    let up = updater(&fake, "0.9.0", &program, &[]).with_restart(|| {}).with_download_dir(&downloads);
    up.check_now().await;
    up.fetch_installer().expect("starts");
    until("it ends", || {
        matches!(up.status().installer.map(|i| i.phase), Some(InstallerPhase::Ready | InstallerPhase::Failed))
    })
    .await;
    assert_eq!(up.status().installer.expect("installer").phase, InstallerPhase::Failed);
    assert!(up.installer_file().is_none());
    assert!(std::fs::read_dir(&downloads).map_or(true, |mut d| d.next().is_none()));
}

#[tokio::test]
async fn a_mac_and_a_container_are_pointed_to_their_own_way() {
    let (fake, feed) = github().await;
    let mac_platform = Platform { os: "darwin", arch: "arm64" };
    let mut release = publish(&fake, "0.10.0", NEW, &key());
    release["assets"].as_array_mut().expect("assets").push(asset(&fake.base, &archive_name("0.10.0", mac_platform), 3));
    set_feed(&feed, vec![release]);
    let dir = tempfile::tempdir().expect("folder");
    let program = install_dir(dir.path(), "archive");
    let mac = updater(&fake, "0.9.0", &program, &[]).with_restart(|| {}).with_platform(mac_platform);
    let st = mac.check_now().await;
    assert!(!st.can_apply && st.reason.as_deref().is_some_and(|r| r.contains("On a Mac")), "{st:?}");
    let docker = updater(&fake, "0.9.0", &program, &[]).with_restart(|| {}).with_container(true);
    let st = docker.check_now().await;
    assert_eq!(
        (st.method, st.image.as_deref()),
        (Some(Method::Docker), Some("ghcr.io/wittywilla/wittymediaserver:latest"))
    );
    assert!(docker.apply().is_err());
}

#[tokio::test]
async fn downloads_only_come_from_the_projects_releases() {
    let fake = Fake::start(|path, _| match path {
        "/away" => {
            Reply { status: 302, headers: vec![("location".into(), "https://evil.example/x".into())], body: vec![] }
        }
        _ => Reply::ok(b"ok".to_vec()),
    })
    .await;
    // A release build allows GitHub's hosts over https, and nothing else, this machine included.
    let real = Fetcher::new("test").expect("fetcher");
    for refused in [
        fake.base.clone() + "/x",
        "https://evil.example/x".into(),
        "http://github.com/x".into(),
        "https://github.com:8443/x".into(),
        "https://user@github.com/x".into(),
    ] {
        assert!(matches!(real.small(&refused, 10).await, Err(crate::Error::Refused(_))), "{refused}");
    }
    // Even a development fetcher won't follow a redirect away from this machine.
    let dev = Fetcher::for_development("test", &fake.base).expect("fetcher");
    assert!(dev.small(&format!("{}/away", fake.base), 10).await.is_err());
    assert_eq!(dev.small(&format!("{}/fine", fake.base), 10).await.expect("ok"), b"ok");
    // And a file bigger than its limit is refused.
    assert!(matches!(dev.small(&format!("{}/fine", fake.base), 1).await, Err(crate::Error::TooLarge(_))));
}

#[tokio::test]
async fn the_check_sleeps_until_due_and_follows_the_setting() {
    let (fake, feed) = github().await;
    set_feed(&feed, vec![]);
    let dir = tempfile::tempdir().expect("folder");
    let up = updater(&fake, "0.9.0", dir.path(), &[]);
    let on = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let flag = on.clone();
    let runner = up.clone();
    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let told = heard.clone();
    let task = tokio::spawn(async move {
        runner
            .run_every(
                Duration::from_millis(30),
                Duration::from_millis(80),
                Duration::ZERO,
                move || flag.load(Ordering::SeqCst),
                |version| {
                    told.lock().expect("told").push(version);
                    std::future::ready(())
                },
            )
            .await;
    });
    until("the first check", || fake.hits() >= 1).await;
    until("the second check", || fake.hits() >= 2).await;
    assert!(heard.lock().expect("heard").is_empty(), "there is nothing newer");
    set_feed(&feed, vec![publish(&fake, "0.9.1", NEW, &key())]);
    until("the newer version", || heard.lock().expect("heard").first().is_some_and(|v| v == "0.9.1")).await;
    on.store(false, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let seen = fake.hits();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(fake.hits(), seen, "off means no checks");
    task.abort();
}
