// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the tests of the module host share: modules that run the test program itself, and a server to ask.

use std::{
    collections::BTreeMap,
    future::Future,
    path::Path,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};
use witty_api::{
    Problem,
    host::*,
    module::{Person, PersonKindsOff},
};
use wms_modules::{Answer, ChannelKind, Launcher, Modules, Play, Setup};

/// Modules that run this test program, each in its box as on the server.
pub async fn open(dir: &Path) -> (wms_db::Db, Modules) {
    let data = dir.join("data");
    // Modules that were just stopped let go of the folder once their last task has ended, a moment later.
    let db = until("the data folder to be free", || async {
        match wms_db::Db::open(&data) {
            Err(wms_db::Error::InUse(_)) => None,
            db => Some(db.unwrap()),
        }
    })
    .await;
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec();
    let launcher = cfg!(any(unix, windows)).then(|| Launcher::new(env!("CARGO_BIN_EXE_wms-modules-launcher").into()));
    let setup = Setup { launcher, command: Some(command), ..Setup::default() };
    let m = Modules::open_with(db.clone(), &data, "0.10.0-alpha", setup).await.unwrap();
    waive(&m).await;
    (db, m)
}

/// Lets the modules run without whatever this system lacks of their box: these tests are about something else.
pub async fn waive(m: &Modules) {
    m.waive(&wms_modules::Layers::NAMES.map(Into::into), &wms_modules::Actor::default()).await.unwrap();
}

/// Waits until `f` answers something, for up to 30 seconds.
pub async fn until<T, F: Future<Output = Option<T>>>(what: &str, f: impl Fn() -> F) -> T {
    for _ in 0..600 {
        if let Some(t) = f().await {
            return t;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what} never happened");
}

/// The code of what went wrong.
pub fn code<T: std::fmt::Debug>(r: Result<T, witty_api::Problem>) -> String {
    r.unwrap_err().code
}

pub fn count(data: &Path, sql: &str) -> i64 {
    let c = rusqlite::Connection::open(data.join("data").join(wms_db::FILE)).unwrap();
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// A server with two libraries, of which account 2 may open the first, and two people.
#[derive(Default)]
pub struct House {
    /// What the modules show on the Tasks page, by module and key.
    pub shown: Mutex<BTreeMap<String, ActivityPut>>,
    /// Why nobody may play now, as a problem's code.
    pub no_play: Mutex<Option<&'static str>>,
    /// Rings when the time of whoever plays is up.
    pub time_up: Arc<tokio::sync::Notify>,
    /// Whether people who aren't administrators may see statistics.
    pub open_stats: Mutex<bool>,
    /// The kinds that are off for account 2.
    pub kinds_off: Mutex<Vec<PersonKindsOff>>,
    /// Whether a tuner's channels are off for account 1.
    pub no_tuner: Mutex<bool>,
    /// Whether games are off for account 1.
    pub no_games: Mutex<bool>,
    /// What broke off there, and why.
    pub failed: Mutex<Vec<(String, String)>>,
    /// The folder of its library of films, when a test has a real one.
    pub films: Mutex<Option<String>>,
}

impl wms_modules::Server for House {
    fn libraries(&self, person: Option<i64>) -> Answer<'_, Vec<Library>> {
        let one = |id: &str| Library {
            id: id.into(),
            name: id.into(),
            kind: "videos".into(),
            paths: vec!["/srv/films".into()],
            ..Default::default()
        };
        let all = if person == Some(2) { vec![one("1")] } else { vec![one("1"), one("2")] };
        Box::pin(async move { Ok(all) })
    }

    fn users(&self) -> Answer<'_, Vec<User>> {
        let one = |id: &str, name: &str| User { id: id.into(), name: name.into(), admin: id == "1", avatar: None };
        Box::pin(async move { Ok(vec![one("1", "ada"), one("2", "sam")]) })
    }

    fn info(&self) -> Answer<'_, ServerInfo> {
        let (address, name) = ("http://192.168.1.20:9797".into(), "Home".into());
        Box::pin(async move { Ok(ServerInfo { address, name, version: "0.10.0".into(), logo_consent: false }) })
    }

    fn person(&self, id: i64) -> Answer<'_, Person> {
        let person =
            |name: &str| Person { id: id.to_string(), name: name.into(), admin: id == 1, ..Default::default() };
        let kinds_off = self.kinds_off.lock().unwrap().clone();
        let answer = match id {
            1 => {
                let off = *self.no_games.lock().unwrap();
                Ok(Person { kinds_off: off.then_some(PersonKindsOff::Game).into_iter().collect(), ..person("ada") })
            }
            // Sam has switches of two modules off.
            2 => Ok(Person {
                limits: vec!["maths.add".into(), "tv.live".into()],
                limited: true,
                kinds_off,
                ..person("sam")
            }),
            _ => Err(Problem::new(404, "WM4001", "It isn't there", "there is no such person")),
        };
        Box::pin(async move { answer })
    }

    fn items_allowed(&self, person: i64, items: Vec<String>) -> Answer<'_, Vec<bool>> {
        Box::pin(async move { Ok(items.iter().map(|i| person == 1 || i == "1").collect()) })
    }

    fn ratings_allowed(&self, person: i64, ratings: Vec<RatingValue>) -> Answer<'_, Vec<bool>> {
        Box::pin(async move { Ok(ratings.iter().map(|r| person == 1 || r.value == "PG").collect()) })
    }

    fn unrated_allowed(&self, person: i64, _: PlayStartKind) -> Answer<'_, bool> {
        Box::pin(async move { Ok(person == 1) })
    }

    fn channel_allowed(&self, person: i64, channel: ChannelKind) -> Answer<'_, bool> {
        let tuner = person == 1 && !*self.no_tuner.lock().unwrap();
        Box::pin(async move { Ok(matches!(person, 1 | 2) && (tuner || channel == ChannelKind::Library)) })
    }

    fn time_left(&self, _: i64) -> Answer<'_, ()> {
        let up = *self.no_play.lock().unwrap() == Some("WM4012");
        let answer =
            if up { Err(Problem::new(403, "WM4012", "Screen time is used up", "no time is left")) } else { Ok(()) };
        Box::pin(async move { answer })
    }

    fn library_folders(&self) -> Answer<'_, Vec<wms_modules::LibraryFolders>> {
        let folder = self.films.lock().unwrap().clone().unwrap_or_else(|| "/srv/films".into());
        let films = wms_modules::LibraryFolders { id: 1, kind: "movies".into(), folders: vec![folder] };
        Box::pin(async move { Ok(vec![films]) })
    }

    fn play(&self, _: i64, _: PlayStartKind) -> Answer<'_, Arc<dyn Play>> {
        let answer = match *self.no_play.lock().unwrap() {
            Some(code) => Err(Problem::new(403, code, "Not now", "they may not play")),
            None => Ok(Arc::new(Going(self.time_up.clone())) as Arc<dyn Play>),
        };
        Box::pin(async move { answer })
    }

    fn stats_access(&self, person: i64) -> Answer<'_, StatsAccess> {
        let visible = person == 1 || *self.open_stats.lock().unwrap();
        Box::pin(async move { Ok(StatsAccess { visible, full: person == 1 }) })
    }

    fn stats_catalog(&self, full: bool) -> Answer<'_, StatsCatalog> {
        let series = if full { vec!["cpu".into()] } else { vec![] };
        Box::pin(async move { Ok(StatsCatalog { series, every_sec: 2, ..Default::default() }) })
    }

    fn stats_now(&self, full: bool, sections: Vec<String>) -> Answer<'_, StatsNow> {
        let name = full.then(|| sections.join("+"));
        Box::pin(async move {
            Ok(StatsNow { server: Some(StatsServer { name, ..Default::default() }), ..Default::default() })
        })
    }

    fn stats_history(&self, _: String, series: Vec<String>) -> Answer<'_, StatsHistory> {
        let series = series.into_iter().map(|s| (s, vec![1.0])).collect();
        Box::pin(async move { Ok(StatsHistory { series, ..Default::default() }) })
    }

    fn stats_drives(&self) -> Answer<'_, StatsDrives> {
        Box::pin(async move { Ok(StatsDrives::default()) })
    }

    fn stats_report(&self, person: i64, _: bool) -> Answer<'_, StatsReport> {
        Box::pin(async move { Ok(StatsReport { generated_at: person, ..Default::default() }) })
    }

    fn playing(&self) -> usize {
        3
    }

    fn activity_failed(&self, module: &str, key: &str, why: &str) {
        self.activity(module, key, None);
        self.failed.lock().unwrap().push((format!("{module}/{key}"), why.to_owned()));
    }

    fn activity(&self, module: &str, key: &str, now: Option<ActivityPut>) {
        let (mut shown, at) = (self.shown.lock().unwrap(), format!("{module}/{key}"));
        match now {
            Some(a) => shown.insert(at, a),
            None => shown.remove(&at),
        };
    }
}

/// Something that is played until its time is up.
struct Going(Arc<tokio::sync::Notify>);

impl Play for Going {
    fn goes_on(&self) {}

    fn ended(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(self.0.notified())
    }
}
