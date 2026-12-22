// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the tests of the module host share: modules that run the test program itself, and a server to ask.

use std::{collections::BTreeMap, path::Path, sync::Mutex, time::Duration};
use witty_api::{Problem, host::ActivityPut, module::Person};
use wms_modules::Modules;

/// Modules that run this test program.
pub async fn open(dir: &Path) -> (wms_db::Db, Modules) {
    let data = dir.join("data");
    let db = wms_db::Db::open(&data).unwrap();
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec();
    let m = Modules::open_running(db.clone(), &data, "0.10.0-alpha", Some(command)).await.unwrap();
    (db, m)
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
    /// What broke off there, and why.
    pub failed: Mutex<Vec<(String, String)>>,
}

impl wms_modules::Server for House {
    fn libraries(&self, person: Option<i64>) -> wms_modules::Answer<'_, Vec<witty_api::host::Library>> {
        let one = |id: &str| witty_api::host::Library { id: id.into(), name: id.into(), kind: "videos".into() };
        let all = if person == Some(2) { vec![one("1")] } else { vec![one("1"), one("2")] };
        Box::pin(async move { Ok(all) })
    }

    fn users(&self) -> wms_modules::Answer<'_, Vec<witty_api::host::User>> {
        let one = |id, name: &str| witty_api::host::User { id, name: name.into(), admin: id == 1, avatar: None };
        Box::pin(async move { Ok(vec![one(1, "ada"), one(2, "sam")]) })
    }

    fn info(&self) -> wms_modules::Answer<'_, witty_api::host::ServerInfo> {
        let (address, name) = ("http://192.168.1.20:9797".into(), "Home".into());
        Box::pin(async move { Ok(witty_api::host::ServerInfo { address, name, version: "0.10.0".into() }) })
    }

    fn person(&self, id: i64) -> wms_modules::Answer<'_, Person> {
        let person = |name: &str| Person { id, name: name.into(), admin: id == 1, ..Default::default() };
        let answer = match id {
            1 => Ok(person("ada")),
            2 => Ok(person("sam")),
            _ => Err(Problem::new(404, "WM4001", "It isn't there", "there is no such person")),
        };
        Box::pin(async move { answer })
    }

    fn ratings_allowed(&self, _: i64, r: Vec<witty_api::host::RatingValue>) -> wms_modules::Answer<'_, Vec<bool>> {
        Box::pin(async move { Ok(vec![true; r.len()]) })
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
