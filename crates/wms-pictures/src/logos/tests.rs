// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The service, over a store in memory, a clock that does not wait, and a fake source that answers as Wikidata and
//! Commons do. Nothing here opens a connection.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use image::{Rgba, RgbaImage};
use serde_json::json;

use super::variants::tests::{alpha_at, disc_with_letter, png_of};
use super::*;

// -------------------------------------------------------------------------------------------------------------
// A store in memory
// -------------------------------------------------------------------------------------------------------------

#[derive(Default)]
struct Inner {
    rows: Vec<(String, Logo)>, // the key, and the row
    settings: BTreeMap<String, String>,
}

#[derive(Clone, Default)]
struct MemStore(Arc<Mutex<Inner>>);

impl MemStore {
    fn rows(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap()
    }
}

fn reset_row(g: &mut Logo, status: LogoStatus) {
    g.status = status;
    g.file.clear();
    g.source.clear();
    g.source_url.clear();
    g.license.clear();
    g.license_url.clear();
    g.credit.clear();
    g.opaque = false;
    g.version += 1;
}

impl LogoStore for MemStore {
    async fn setting(&self, key: &str) -> Result<Option<String>, LogoError> {
        Ok(self.rows().settings.get(key).cloned())
    }

    async fn set_setting(&self, key: &str, value: &str) -> Result<(), LogoError> {
        self.rows().settings.insert(key.into(), value.into());
        Ok(())
    }

    async fn ensure(&self, kind: LogoKind, key: &str, name: &str) -> Result<Logo, LogoError> {
        let mut s = self.rows();
        let key = format!("{}|{key}", kind.as_str());
        if let Some((_, g)) = s.rows.iter().find(|(k, _)| *k == key) {
            return Ok(g.clone());
        }
        let mut g = Logo::blank(kind, name);
        g.id = s.rows.len() as i64 + 1;
        s.rows.push((key, g.clone()));
        Ok(g)
    }

    async fn by_id(&self, id: i64) -> Result<Option<Logo>, LogoError> {
        Ok(self.rows().rows.iter().find(|(_, g)| g.id == id).map(|(_, g)| g.clone().finish()))
    }

    async fn by_key(&self, kind: LogoKind, key: &str) -> Result<Option<Logo>, LogoError> {
        let key = format!("{}|{key}", kind.as_str());
        Ok(self.rows().rows.iter().find(|(k, _)| *k == key).map(|(_, g)| g.clone().finish()))
    }

    async fn list(
        &self,
        kind: Option<LogoKind>,
        key_part: &str,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<Logo>, usize), LogoError> {
        let mut all: Vec<Logo> = self
            .rows()
            .rows
            .iter()
            .filter(|(k, g)| kind.is_none_or(|x| x == g.kind) && k.split_once('|').unwrap().1.contains(key_part))
            .map(|(_, g)| g.clone().finish())
            .collect();
        all.sort_by_key(|g| g.name.to_lowercase());
        let total = all.len();
        Ok((all.into_iter().skip(offset).take(limit).collect(), total))
    }

    async fn credits(&self) -> Result<Vec<Logo>, LogoError> {
        let mut all: Vec<Logo> = self
            .rows()
            .rows
            .iter()
            .map(|(_, g)| g.clone().finish())
            .filter(|g| g.status == LogoStatus::Found)
            .collect();
        all.sort_by_key(|g| g.name.to_lowercase());
        Ok(all)
    }

    async fn counts(&self) -> Result<Vec<(LogoStatus, usize)>, LogoError> {
        let s = self.rows();
        Ok([LogoStatus::Pending, LogoStatus::Found, LogoStatus::None, LogoStatus::Text]
            .into_iter()
            .map(|st| (st, s.rows.iter().filter(|(_, g)| g.status == st).count()))
            .collect())
    }

    async fn next_pending(&self) -> Result<Option<Logo>, LogoError> {
        Ok(self.rows().rows.iter().find(|(_, g)| g.status == LogoStatus::Pending).map(|(_, g)| g.clone().finish()))
    }

    async fn reopen_given_up(&self) -> Result<(), LogoError> {
        for (_, g) in &mut self.rows().rows {
            if g.status == LogoStatus::None {
                g.status = LogoStatus::Pending;
            }
        }
        Ok(())
    }

    async fn downloaded(&self, kind: LogoKind, except: i64) -> Result<Vec<Logo>, LogoError> {
        Ok(self
            .rows()
            .rows
            .iter()
            .map(|(_, g)| g.clone().finish())
            .filter(|g| g.kind == kind && g.has && !g.source.is_empty() && g.source != SOURCE_OWNER && g.id != except)
            .collect())
    }

    async fn with_files(&self) -> Result<Vec<Logo>, LogoError> {
        Ok(self.rows().rows.iter().map(|(_, g)| g.clone().finish()).filter(|g| !g.file.is_empty()).collect())
    }

    async fn forget_downloaded(&self, kind: Option<LogoKind>) -> Result<Vec<String>, LogoError> {
        let mut files = Vec::new();
        for (_, g) in &mut self.rows().rows {
            if g.status == LogoStatus::Found && g.source != SOURCE_OWNER && kind.is_none_or(|k| k == g.kind) {
                files.push(g.file.clone());
                reset_row(g, LogoStatus::Pending);
            }
        }
        Ok(files)
    }

    async fn save_found(&self, id: i64, f: &Found) -> Result<(), LogoError> {
        for (_, g) in &mut self.rows().rows {
            if g.id == id {
                g.status = LogoStatus::Found;
                g.source = f.candidate.source.clone();
                g.source_url = f.candidate.page_url.clone();
                g.license = f.candidate.license.clone();
                g.license_url = f.candidate.license_url.clone();
                g.credit = f.candidate.credit.clone();
                g.file = f.file.clone();
                g.opaque = f.opaque;
                g.version = f.version;
            }
        }
        Ok(())
    }

    async fn mark_tried(&self, id: i64, status: Option<LogoStatus>, _at: i64) -> Result<(), LogoError> {
        for (_, g) in &mut self.rows().rows {
            if g.id == id
                && let Some(st) = status
            {
                g.status = st;
            }
        }
        Ok(())
    }

    async fn reset(&self, id: i64, status: LogoStatus) -> Result<(), LogoError> {
        for (_, g) in &mut self.rows().rows {
            if g.id == id {
                reset_row(g, status);
            }
        }
        Ok(())
    }

    async fn set_drawing(&self, id: i64, d: Drawing) -> Result<(), LogoError> {
        for (_, g) in &mut self.rows().rows {
            if g.id == id {
                (g.draw, g.cut) = (d.draw, d.cut);
            }
        }
        Ok(())
    }

    async fn replace_file(&self, id: i64, old: &str, new: &str, opaque: bool, version: i64) -> Result<bool, LogoError> {
        for (_, g) in &mut self.rows().rows {
            if g.id == id && g.file == old {
                (g.file, g.opaque, g.version) = (new.into(), opaque, version);
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn bump(&self, id: i64) -> Result<(), LogoError> {
        for (_, g) in &mut self.rows().rows {
            if g.id == id {
                g.version += 1;
            }
        }
        Ok(())
    }
}

// -------------------------------------------------------------------------------------------------------------
// A clock that does not wait, and a source that is a fake
// -------------------------------------------------------------------------------------------------------------

#[derive(Clone, Default)]
struct TestClock(Arc<AtomicI64>);

impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        1_700_000_000_000 + self.0.load(Ordering::SeqCst)
    }

    async fn sleep(&self, d: Duration) {
        self.0.fetch_add(d.as_millis() as i64, Ordering::SeqCst);
    }
}

/// Answers as Wikidata and Commons do, and counts how often it was asked.
#[derive(Clone)]
struct FakeWikimedia {
    calls: Arc<AtomicUsize>,
    license: &'static str,
    picture: Arc<Vec<u8>>,
}

impl Transport for FakeWikimedia {
    async fn get(&self, request: HttpRequest) -> Result<HttpReply, TransportError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let url = url::Url::parse(&request.url).unwrap();
        let q: BTreeMap<String, String> = url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        let action = q.get("action").map(String::as_str);
        let ok = |v: serde_json::Value| Ok(HttpReply { status: 200, body: v.to_string().into_bytes() });
        match (url.host_str().unwrap(), action) {
            ("upload.wikimedia.org", _) => Ok(HttpReply { status: 200, body: (*self.picture).clone() }),
            (_, Some("wbsearchentities")) => ok(json!({"search": [{"id": "Q1"}, {"id": "Q2"}]})),
            (_, Some("wbgetentities")) => ok(json!({"entities": {
                "Q1": {"labels": {"en": {"value": "Acme Studio"}}, "descriptions": {"en": {"value": "American film studio"}},
                    "claims": {"P154": [{"rank": "normal", "mainsnak": {"datavalue": {"value": "Acme logo.svg"}}}]}},
                // The same name, and not a company: the right word is missing from what it is.
                "Q2": {"labels": {"en": {"value": "Acme Studio"}}, "descriptions": {"en": {"value": "1999 album"}},
                    "claims": {"P154": [{"rank": "normal", "mainsnak": {"datavalue": {"value": "Album cover.png"}}}]}},
            }})),
            (_, Some("query")) => ok(json!({"query": {"pages": {"1": {"title": "File:Acme logo.svg", "imageinfo": [{
                "thumburl": "https://upload.wikimedia.org/acme.png",
                "descriptionurl": "https://commons.wikimedia.org/wiki/File:Acme_logo.svg",
                "extmetadata": {"LicenseShortName": {"value": self.license}, "Artist": {"value": "<a href='x'>Some Author</a>"}},
            }]}}}})),
            _ => Ok(HttpReply { status: 404, body: Vec::new() }),
        }
    }
}

type TestLogos = Logos<MemStore, WikimediaSource<FakeWikimedia, TestClock>, TestClock>;

struct Setup {
    logos: Arc<TestLogos>,
    store: MemStore,
    calls: Arc<AtomicUsize>,
    _dir: tempfile::TempDir,
}

fn setup(license: &'static str) -> Setup {
    let mut m = RgbaImage::new(40, 20);
    for y in 5..15 {
        for x in 10..30 {
            m.put_pixel(x, y, Rgba([10, 10, 10, 255]));
        }
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let transport = FakeWikimedia { calls: calls.clone(), license, picture: Arc::new(png_of(&m)) };
    let clock = TestClock::default();
    let source =
        WikimediaSource::with_endpoints(transport, clock.clone(), "https://wikidata.test/w", "https://commons.test/w");
    let dir = tempfile::tempdir().unwrap();
    let store = MemStore::default();
    let logos = Logos::new(store.clone(), LogoDir::new(dir.path()), source, clock, Duration::from_nanos(1));
    Setup { logos, store, calls, _dir: dir }
}

/// A service with no source, for what needs none.
fn offline() -> (Arc<Logos<MemStore, NoSource, TestClock>>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    (Logos::new(MemStore::default(), LogoDir::new(dir.path()), NoSource, TestClock::default(), Duration::ZERO), dir)
}

/// Waits for the background work a lookup starts, so the test's folder is not removed under it.
async fn settled<S: LogoStore, R: LogoSource, C: Clock>(l: &Logos<S, R, C>) {
    for _ in 0..2000 {
        if !l.is_running() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the logo service was still running when the test ended");
}

fn candidate(source: &str) -> LogoCandidate {
    LogoCandidate { source: source.into(), ..LogoCandidate::default() }
}

// -------------------------------------------------------------------------------------------------------------
// Tests
// -------------------------------------------------------------------------------------------------------------

#[tokio::test]
async fn the_service_asks_nobody_without_consent() {
    let s = setup("PD-textlogo");
    let got = s.logos.lookup(&[LogoRef { kind: "studio".into(), name: "Acme Studio".into() }], true).await.unwrap();
    assert!(got.len() == 1 && !got[0].has, "{got:?}");
    settled(&s.logos).await;
    s.logos.work().await; // what a kick runs
    assert_eq!(s.calls.load(Ordering::SeqCst), 0, "requests before anyone agreed");
    assert!(matches!(s.logos.candidates(&got[0], "").await, Err(LogoError::NotAgreed)));
    assert_eq!(s.logos.consent().await.unwrap(), Consent::Unasked);
}

#[tokio::test]
async fn downloads_after_consent_and_credits() {
    let s = setup("PD-textlogo");
    s.logos.ensure(LogoKind::Studio, "Acme Studio").await.unwrap();
    s.store.set_setting(SETTING_CONSENT, CONSENT_VERSION).await.unwrap();
    let report = s.logos.work().await;
    assert_eq!(report.looked_up, 1);
    let g = s.logos.logo_for(LogoKind::Studio, "acme studio").await.unwrap().unwrap();
    assert!(g.has, "{g:?}");
    assert_eq!((g.license.as_str(), g.credit.as_str()), ("PD-textlogo", "Some Author"));
    assert!(g.source_url.starts_with("https://commons"), "{g:?}");
    for v in ["white", "dark", "original"] {
        assert!(s.logos.image_path(&g, v).unwrap().is_file(), "{v}");
    }
    assert_eq!(s.logos.credits().await.unwrap().len(), 1);
    // Declining and asking to remove them takes them away again.
    s.logos.set_consent(false, true).await.unwrap();
    let after = s.logos.logo_for(LogoKind::Studio, "Acme Studio").await.unwrap().unwrap();
    assert!(!after.has, "still has a logo after declining");
    assert!(!s.logos.dir().path_for(&g.file, "white").exists(), "the file is still there");
    assert_eq!(s.logos.consent().await.unwrap(), Consent::No);
    settled(&s.logos).await;
}

/// The names that wait are looked for when the server starts and after each scan (LIB-119).
#[tokio::test]
async fn pending_names_are_looked_for_at_start_and_after_a_scan() {
    for at_start in [true, false] {
        let s = setup("PD-textlogo");
        s.logos.ensure(LogoKind::Studio, "Acme Studio").await.unwrap();
        s.store.set_setting(SETTING_CONSENT, CONSENT_VERSION).await.unwrap();
        if at_start {
            s.logos.at_start();
        } else {
            s.logos.after_scan();
        }
        // The run is in the background; give it the turns it needs.
        let mut found = false;
        for _ in 0..500 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            found = s.logos.logo_for(LogoKind::Studio, "Acme Studio").await.unwrap().is_some_and(|g| g.has);
            if found {
                break;
            }
        }
        assert!(found, "at start: {at_start}");
        settled(&s.logos).await;
    }
}

/// A file with a licence that does not allow this is never taken.
#[tokio::test]
async fn skips_unfree_files() {
    let s = setup("CC BY-NC 4.0");
    s.logos.ensure(LogoKind::Studio, "Acme Studio").await.unwrap();
    s.store.set_setting(SETTING_CONSENT, CONSENT_VERSION).await.unwrap();
    s.logos.work().await;
    let g = s.logos.logo_for(LogoKind::Studio, "Acme Studio").await.unwrap().unwrap();
    assert!(!g.has && g.status == LogoStatus::None, "{g:?}");
    // Agreeing again looks again for what was given up on.
    s.logos.set_consent(true, false).await.unwrap();
    settled(&s.logos).await;
}

/// A transport that is never answered.
#[derive(Clone)]
struct Down;

impl Transport for Down {
    async fn get(&self, _request: HttpRequest) -> Result<HttpReply, TransportError> {
        Err(TransportError("no connection".into()))
    }
}

#[tokio::test]
async fn a_source_that_is_away_stops_the_run_and_keeps_the_name_pending() {
    let dir = tempfile::tempdir().unwrap();
    let clock = TestClock::default();
    let store = MemStore::default();
    let l = Logos::new(
        store.clone(),
        LogoDir::new(dir.path()),
        WikimediaSource::new(Down, clock.clone()),
        clock,
        Duration::ZERO,
    );
    l.ensure(LogoKind::Studio, "Acme Studio").await.unwrap();
    l.ensure(LogoKind::Studio, "Other Studio").await.unwrap();
    store.set_setting(SETTING_CONSENT, CONSENT_VERSION).await.unwrap();
    let report = l.work().await;
    assert_eq!(report.looked_up, 0);
    assert_eq!(report.stopped, Some(("Acme Studio".into(), "no connection".into())));
    let g = l.logo_for(LogoKind::Studio, "Acme Studio").await.unwrap().unwrap();
    assert_eq!(g.status, LogoStatus::Pending, "the next run tries again");
}

/// The owner's own logo needs no agreement and survives declining.
#[tokio::test]
async fn own_logo_stays_after_declining() {
    let (l, _dir) = offline();
    let g = l.ensure(LogoKind::Network, "Local Access").await.unwrap();
    let mut m = RgbaImage::new(8, 8);
    m.put_pixel(3, 3, Rgba([9, 9, 9, 255]));
    let got = l.upload(&g, png_of(&m)).await.unwrap();
    assert!(got.has && got.source == SOURCE_OWNER, "{got:?}");
    l.set_consent(false, true).await.unwrap();
    let after = l.logo_for(LogoKind::Network, "Local Access").await.unwrap().unwrap();
    assert!(after.has, "the owner's own logo was removed");
    // Nothing is looked for without a source, even after agreeing.
    l.set_consent(true, false).await.unwrap();
    assert!(!l.is_running());
}

#[tokio::test]
async fn forgetting_one_kind_leaves_the_others() {
    let (l, _dir) = offline();
    let a = l.ensure(LogoKind::Network, "Meadow Network").await.unwrap();
    let b = l.ensure(LogoKind::Studio, "Meadow Studio").await.unwrap();
    for g in [&a, &b] {
        let mut g = g.clone();
        l.keep(&mut g, png_of(&disc_with_letter()), &candidate("wikimedia")).await.unwrap();
    }
    assert_eq!(l.forget_downloaded(Some(LogoKind::Network)).await.unwrap(), 1);
    assert!(!l.by_id(a.id).await.unwrap().has);
    assert!(l.by_id(b.id).await.unwrap().has);
    assert_eq!(l.downloaded(LogoKind::Studio, 0).await.unwrap().len(), 1);
    assert_eq!(l.downloaded(LogoKind::Studio, b.id).await.unwrap().len(), 0);
}

#[tokio::test]
async fn lookup_answers_for_every_name_in_order() {
    let (l, _dir) = offline();
    let refs = [
        LogoRef { kind: "network".into(), name: "Open Network".into() },
        LogoRef { kind: "nonsense".into(), name: "Skipped".into() },
        LogoRef { kind: "studio".into(), name: " -- ".into() },
        LogoRef { kind: "studio".into(), name: "Open Studio, Inc.".into() },
    ];
    let seen = l.lookup(&refs, false).await.unwrap();
    assert_eq!(seen.len(), 2);
    assert!(seen.iter().all(|g| g.id == 0 && g.status == LogoStatus::Pending), "nobody asked yet: {seen:?}");
    let made = l.lookup(&refs, true).await.unwrap();
    assert!(made.iter().all(|g| g.id != 0));
    // As this screen wrote it.
    let again = l.lookup(&[LogoRef { kind: "studio".into(), name: "OPEN STUDIO".into() }], false).await.unwrap();
    assert_eq!((again[0].id, again[0].name.as_str()), (made[1].id, "OPEN STUDIO"));
}

#[tokio::test]
async fn list_pages_and_searches_by_name() {
    let (l, _dir) = offline();
    for n in ["Open Network", "Open_Studio", "Other", "100% Pictures"] {
        l.ensure(LogoKind::Network, n).await.unwrap();
    }
    l.ensure(LogoKind::Studio, "Open Pictures").await.unwrap();
    let (all, total) = l.list(None, "", 0, 0).await.unwrap();
    assert_eq!((total, all.len()), (5, 5));
    let (found, total) = l.list(Some(LogoKind::Network), "open", 100, 0).await.unwrap();
    assert_eq!((total, found.len()), (2, 2), "by kind and name");
    let (page, total) = l.list(None, "open", 1, 1).await.unwrap();
    assert_eq!((total, page.len()), (3, 1), "a page");
    assert_eq!(l.list(None, "%", 100, 0).await.unwrap().1, 5, "a name with nothing to search on is everything");
    assert_eq!(l.list(None, "' OR 1=1 --", 100, 0).await.unwrap().1, 0, "that's only words");
    let counts = l.counts().await.unwrap();
    assert_eq!(counts.len(), 4);
    assert_eq!(counts[0], (LogoStatus::Pending, 5));
}

/// Logos kept before the drawing changed are drawn again from their originals, once.
#[tokio::test]
async fn remake_variants_redraws_kept_logos() {
    let (l, _dir) = offline();
    let mut g = l.ensure(LogoKind::Network, "Some Network").await.unwrap();
    l.keep(&mut g, png_of(&disc_with_letter()), &candidate("test")).await.unwrap();
    // Pretend it was drawn the old way: the white picture is all solid.
    let before = l.by_id(g.id).await.unwrap();
    let solid = RgbaImage::from_pixel(80, 80, Rgba([255, 255, 255, 255]));
    std::fs::write(l.dir().path_for(&before.file, "white"), png_of(&solid)).unwrap();
    l.remake_variants().await.unwrap();
    let after = l.by_id(g.id).await.unwrap();
    assert!(after.version == before.version + 1 && after.file != before.file, "the version didn't move on");
    assert!(!l.dir().path_for(&before.file, "white").exists(), "the old pictures were left behind");
    let b = std::fs::read(l.image_path(&after, "white").unwrap()).unwrap();
    assert!(alpha_at(&b, 40, 40) <= 40, "the redrawn white picture still has its letter filled in");
    // Once is enough.
    l.remake_variants().await.unwrap();
    assert_eq!(l.by_id(g.id).await.unwrap().version, after.version, "the logos were redrawn a second time");
}

fn white_alpha<S: LogoStore, R: LogoSource, C: Clock>(l: &Logos<S, R, C>, g: &Logo, x: u32, y: u32) -> u8 {
    alpha_at(&std::fs::read(l.image_path(g, "white").unwrap()).unwrap(), x, y)
}

/// A drawing chosen by hand, and an administrator's own white version, stay through the redraw at start and a new
/// download of the logo.
#[tokio::test]
async fn choices_survive_redraw_and_download() {
    let (l, _dir) = offline();
    let mut g = l.ensure(LogoKind::Network, "Some Network").await.unwrap();
    l.keep(&mut g, png_of(&disc_with_letter()), &candidate("test")).await.unwrap();
    g = l.by_id(g.id).await.unwrap();
    assert!(white_alpha(&l, &g, 40, 40) <= 40, "the automatic drawing should cut the bar out");
    g = l.set_drawing(&g, "shape", 0).await.unwrap();
    assert!(g.draw == Draw::Shape && white_alpha(&l, &g, 40, 40) >= 200, "the shape drawing wasn't drawn at once");
    // The redraw at start, as after an update.
    l.store().set_setting(SETTING_MATTE_VERSION, "").await.unwrap();
    l.remake_variants().await.unwrap();
    g = l.by_id(g.id).await.unwrap();
    assert!(g.draw == Draw::Shape && white_alpha(&l, &g, 40, 40) >= 200, "the redraw forgot the chosen drawing");
    // A new download of the logo.
    l.keep(&mut g, png_of(&disc_with_letter()), &candidate("test")).await.unwrap();
    g = l.by_id(g.id).await.unwrap();
    assert!(g.draw == Draw::Shape && white_alpha(&l, &g, 40, 40) >= 200, "a new download forgot the chosen drawing");

    // Its own white version: a plain square.
    let square = png_of(&RgbaImage::from_pixel(30, 30, Rgba([255, 255, 255, 255])));
    let before = g.version;
    g = l.set_own_variant(&g, "white", square.clone()).await.unwrap();
    assert!(g.version > before && g.own == ["white"], "the own version wasn't recorded: {g:?}");
    let own_white = |g: &Logo| {
        let b = std::fs::read(l.image_path(g, "white").unwrap()).unwrap();
        image::load_from_memory(&b).unwrap().width() == 30
    };
    assert!(own_white(&g), "the white picture isn't the own one");
    l.keep(&mut g, png_of(&disc_with_letter()), &candidate("test")).await.unwrap();
    l.store().set_setting(SETTING_MATTE_VERSION, "").await.unwrap();
    l.remake_variants().await.unwrap();
    g = l.by_id(g.id).await.unwrap();
    assert!(own_white(&g), "a new download or redraw replaced the own white version");
    g = l.remove_own_variant(&g, "white").await.unwrap();
    assert!(!own_white(&g) && g.own.is_empty(), "removing the own version didn't go back to the drawn one");
    assert!(l.set_own_variant(&g, "sideways", square).await.is_err(), "an unknown version was allowed");
    assert!(l.set_drawing(&g, "sparkly", 0).await.is_err());
}

#[tokio::test]
async fn an_own_version_needs_a_logo_and_a_picture() {
    let (l, _dir) = offline();
    let g = l.ensure(LogoKind::Network, "Bare").await.unwrap();
    let square = png_of(&RgbaImage::from_pixel(8, 8, Rgba([1, 2, 3, 255])));
    assert!(matches!(l.set_own_variant(&g, "white", square).await, Err(LogoError::Invalid(_))));
    assert!(l.upload(&g, b"<html></html>".to_vec()).await.is_err(), "not a picture");
    assert!(l.set_status(&g, LogoStatus::Found).await.is_err());
    let text = l.set_status(&g, LogoStatus::Text).await.unwrap();
    assert_eq!(text.status, LogoStatus::Text);
}

#[tokio::test]
async fn a_logo_can_be_copied_from_another_downloaded_one() {
    let s = setup("PD-textlogo");
    s.store.set_setting(SETTING_CONSENT, CONSENT_VERSION).await.unwrap();
    let from = s.logos.ensure(LogoKind::Studio, "Acme Studio").await.unwrap();
    let to = s.logos.ensure(LogoKind::Studio, "Acme Pictures").await.unwrap();
    s.logos.work().await;
    // "Acme Pictures" found the same file; copy anyway from the downloaded one.
    let from = s.logos.by_id(from.id).await.unwrap();
    assert!(from.has);
    let copy = s.logos.copy_from(&to, from.id).await.unwrap();
    assert!(copy.has && copy.license == from.license && copy.credit == from.credit);
    assert!(matches!(s.logos.copy_from(&to, to.id).await, Err(LogoError::NotFound)), "not from itself");
    settled(&s.logos).await;
}

#[tokio::test]
async fn picking_a_candidate_believes_only_the_source() {
    let s = setup("PD-textlogo");
    let g = s.logos.ensure(LogoKind::Studio, "Acme Studio").await.unwrap();
    assert!(matches!(s.logos.pick(&g, "", "Acme logo.svg").await, Err(LogoError::NotAgreed)));
    s.store.set_setting(SETTING_CONSENT, CONSENT_VERSION).await.unwrap();
    let cands = s.logos.candidates(&g, "").await.unwrap();
    assert_eq!((cands.len(), cands[0].exact, cands[0].source_id.as_str()), (1, true, "Acme logo.svg"));
    assert!(matches!(s.logos.pick(&g, "", "Something else.svg").await, Err(LogoError::NotFound)));
    let picked = s.logos.pick(&g, "", "Acme logo.svg").await.unwrap();
    assert!(picked.has && picked.license == "PD-textlogo");
}

// -------------------------------------------------------------------------------------------------------------
// The source's reading of what Wikidata says
// -------------------------------------------------------------------------------------------------------------

#[test]
fn free_licences() {
    let cases = [
        ("Public domain", true),
        ("PD-textlogo", true),
        ("CC0", true),
        ("CC BY 4.0", true),
        ("CC BY-SA 3.0", true),
        ("CC-BY-SA-4.0", true),
        ("CC BY-NC 4.0", false),
        ("CC BY-ND 4.0", false),
        ("CC BY-NC-SA 4.0", false),
        ("Fair use", false),
        ("Non-free logo", false),
        ("", false),
        ("All rights reserved", false),
    ];
    for (license, want) in cases {
        assert_eq!(free_logo_license(license), want, "licence {license:?}");
    }
}

#[test]
fn only_wikimedia_addresses_are_previewed() {
    assert!(is_logo_preview("https://upload.wikimedia.org/a.png"));
    assert!(is_logo_preview("https://wikimedia.org/a.png"));
    for bad in [
        "http://upload.wikimedia.org/a.png",
        "https://evilwikimedia.org/a.png",
        "https://example.com/wikimedia.org",
        "file:///etc/passwd",
        "nonsense",
    ] {
        assert!(!is_logo_preview(bad), "{bad}");
    }
}

#[tokio::test]
async fn a_picture_that_is_not_on_wikimedia_is_not_fetched() {
    let s = setup("PD");
    let c = LogoCandidate { image_url: "https://internal.example/a.png".into(), ..LogoCandidate::default() };
    // The source is reached through the service's own; build one here.
    let src = WikimediaSource::new(
        FakeWikimedia { calls: s.calls.clone(), license: "PD", picture: Arc::new(vec![]) },
        TestClock::default(),
    );
    assert!(src.fetch(&c).await.is_err());
    assert_eq!(s.calls.load(Ordering::SeqCst), 0);
}
