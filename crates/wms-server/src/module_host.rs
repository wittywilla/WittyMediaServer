// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server gives its modules: answers about itself, and news of what happened.

use std::{collections::BTreeMap, net::SocketAddr, sync::Arc};

use jiff::Timestamp;
use wms_core::{Core, Happened, Limits};
use wms_modules::{
    Answer, ModuleProblem, Modules, Server,
    host_api::{Library, ServerInfo, User},
};

/// The server, as its modules ask it.
struct ForModules {
    core: Core,
    db: wms_core::Db,
    /// Where it listens.
    listen: SocketAddr,
    /// The address its owner gives out, when they set one.
    public_url: Option<String>,
}

/// The server, for [`Modules::set_server`].
pub fn server(core: Core, db: wms_core::Db, listen: SocketAddr, public_url: Option<String>) -> Arc<dyn Server> {
    Arc::new(ForModules { core, db, listen, public_url })
}

/// What went wrong in the core, as a module is told it.
fn problem(e: wms_core::Error) -> ModuleProblem {
    match e {
        wms_core::Error::NotFound => ModuleProblem::new(404, "WM4001", "It isn't there", "there is no such person"),
        other => {
            tracing::error!(error = %other, "the server couldn't answer a module");
            ModuleProblem::new(500, "WM3004", "Something went wrong inside", "the server couldn't read it")
        }
    }
}

/// How many items each library has, by its number. One with none isn't there.
async fn item_counts(db: &wms_core::Db) -> Result<BTreeMap<i64, i64>, ModuleProblem> {
    let read = |c: &wms_db::rusqlite::Connection| -> Result<BTreeMap<i64, i64>, wms_library::Error> {
        let mut q = c.prepare_cached("SELECT library_id, count(*) FROM items GROUP BY library_id")?;
        Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
    };
    db.read(read).await.map_err(|error| {
        tracing::error!(%error, "the library couldn't answer a module");
        ModuleProblem::new(500, "WM3004", "Something went wrong inside", "the library couldn't be read")
    })
}

/// A library as modules are told of it. The server says nothing of its folders, which only a module that may change
/// libraries is told, nor of its scans.
fn told_library(l: wms_core::Library, items: &BTreeMap<i64, i64>) -> Library {
    Library {
        id: l.id.to_string(),
        name: l.name,
        kind: l.kind.word().into(),
        read_nfo: false,
        paths: Vec::new(),
        created_at: Timestamp::from_second(l.created_at).unwrap_or(Timestamp::UNIX_EPOCH),
        last_scan_at: None,
        item_count: items.get(&l.id).copied().unwrap_or(0),
        scanning: false,
    }
}

impl Server for ForModules {
    fn libraries(&self, person: Option<i64>) -> Answer<'_, Vec<Library>> {
        Box::pin(async move {
            let limits = match person {
                Some(id) => self.core.account_for_server(id).await.map_err(problem)?.1,
                None => Limits::default(),
            };
            let all = self.core.libraries_for_server().await.map_err(problem)?;
            let items = item_counts(&self.db).await?;
            let seen = all.into_iter().filter(|l| limits.allows_library(l.id));
            Ok(seen.map(|l| told_library(l, &items)).collect())
        })
    }

    fn users(&self) -> Answer<'_, Vec<User>> {
        Box::pin(async move {
            let all = self.core.accounts_for_server().await.map_err(problem)?;
            let one = |a: wms_core::Account| User {
                id: a.id,
                name: a.shown_name().to_owned(),
                admin: a.role == wms_core::Role::Admin,
                avatar: a.picture,
            };
            Ok(all.into_iter().map(one).collect())
        })
    }

    fn info(&self) -> Answer<'_, ServerInfo> {
        Box::pin(async move {
            let address = match &self.public_url {
                Some(url) => url.clone(),
                None => wms_diag::service::home_address(self.listen).await,
            };
            let name = self.core.settings().await.map_err(problem)?.server_name;
            // Modules aren't told yet that the owner agreed to logos, so they look none up.
            Ok(ServerInfo { address, name, version: env!("CARGO_PKG_VERSION").into(), logo_consent: false })
        })
    }
}

/// Tells the modules what happens in the core, as Module API 7's events; and ends what they stream for a sign-in that
/// ended.
pub fn listen(core: &Core, modules: &Modules) {
    let m = modules.clone();
    core.listen(move |h| match h {
        Happened::AccountDeleted(id) => m.publish("user.deleted", serde_json::json!({ "user": id })),
        Happened::SessionEnded(session) => {
            let (m, session) = (m.clone(), *session);
            tokio::spawn(async move { m.session_ended(session).await });
        }
        Happened::LibraryRemoved { id, kind } => {
            m.publish("library.removed", serde_json::json!({ "library": id.to_string(), "kind": kind.word() }));
        }
        Happened::Playing(n) => m.publish("activity.changed", serde_json::json!({ "playing": n })),
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "../../wms-modules/tests/support/package.rs"]
mod support;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{
        support::{manifest, package},
        *,
    };
    use serde_json::{Value, json};
    use std::{
        net::{IpAddr, Ipv4Addr},
        time::Duration,
    };
    use witty::{
        Cx, Module, Problem,
        web::{Json, Router, get},
    };
    use wms_core::{LibraryDraft, LibraryKind, Origin, Role};
    use wms_modules::{Actor, Person, Transcoding, Watcher, host_api::TranscodeRequest};
    use wms_play::hls;

    /// Not a test: the module of the test below, which starts this program again as it.
    #[tokio::test]
    async fn child() {
        if std::env::var(witty_api::wire::env::PROCESS).is_err() {
            return;
        }
        async fn about(cx: Cx) -> Result<Json<Value>, Problem> {
            let h = cx.host();
            let users = match h.list_users().await {
                Ok(u) => json!(u.users),
                Err(p) => json!(p.code),
            };
            let libraries = h.list_libraries().await?.libraries;
            Ok(Json(json!({ "server": h.get_server().await?, "libraries": libraries, "users": users })))
        }
        let _ = Module::new().routes(Router::new().route("/hello", get(about))).run().await;
    }

    async fn ask(m: &Modules, person: &Person) -> Value {
        let r = axum::http::Request::builder().uri("/hello").body(axum::body::Body::empty()).unwrap();
        let a = m.request("about", Some(person.clone()), Some(1), r).await.unwrap();
        assert_eq!(a.status(), 200);
        serde_json::from_slice(&axum::body::to_bytes(a.into_body(), 1 << 20).await.unwrap()).unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_module_asks_the_real_server_and_its_streams_end_with_the_sign_in() {
        let dir = tempfile::tempdir().unwrap();
        let (data, media) = (dir.path().join("data"), dir.path().join("media"));
        std::fs::create_dir_all(&media).unwrap();
        let db = wms_core::Db::open(&data).unwrap();
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let command = [&exe, "--exact", "module_host::tests::child", "--nocapture"].map(Into::into).to_vec();
        let m = Modules::open_running(db.clone(), &data, "0.10.0-alpha", Some(command), false).await.unwrap();
        let core = Core::new(db.clone()).await.unwrap();
        listen(&core, &m);
        let at: SocketAddr = "192.168.1.20:9797".parse().unwrap();
        m.set_server(server(core.clone(), db, at, None)).unwrap();

        // People, libraries, and a child who may open one of them.
        let address = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let origin = Origin { address, here: true, home: true, secure: false, proxied: false };
        let password = || Some("a long password".to_owned());
        let ada = core
            .create_first_account("Ada", "a long password".into(), "tests".into(), Some(core.setup_code()), origin)
            .await
            .unwrap();
        let ada = core.viewer(&ada.token).await.unwrap().unwrap();
        let kim = core.create_account(&ada, "Kim", Role::Kids, None, Some("star:red".into())).await.unwrap();
        let folder = || vec![media.to_string_lossy().into_owned()];
        let draft = |name: &str| LibraryDraft { name: name.into(), kind: LibraryKind::Videos, folders: folder() };
        let (home, _) =
            (core.create_library(draft("Home")).await.unwrap(), core.create_library(draft("Work")).await.unwrap());
        let mut limits = core.limits(&ada, kim.id).await.unwrap();
        limits.libraries = Some([home.id].into());
        core.set_limits(&ada, kim.id, limits).await.unwrap();

        let asks = [("library.read", false), ("users.read", false), ("transcode", false), ("data", false)];
        m.install(&package(dir.path(), &manifest("about", &asks, json!({})), &[]), &Actor::default()).await.unwrap();
        m.set("about", true, asks.iter().map(|(c, _)| (*c).into()).collect(), &Actor::default()).await.unwrap();

        let as_ada = Person { id: ada.account.id, name: "Ada".into(), admin: true, ..Default::default() };
        let seen = ask(&m, &as_ada).await;
        assert_eq!(
            seen["server"],
            json!({"address": "http://192.168.1.20:9797", "name": "WittyMediaServer", "version": env!("CARGO_PKG_VERSION"), "logoConsent": false})
        );
        assert_eq!(seen["libraries"].as_array().unwrap().len(), 2);
        let first = &seen["libraries"][0];
        assert_eq!((&first["id"], &first["name"]), (&json!(home.id.to_string()), &json!("Home")));
        assert_eq!((&first["kind"], &first["itemCount"]), (&json!("videos"), &json!(0)));
        assert!(first.get("paths").is_none(), "its folders are for a module that may change libraries");
        assert_eq!(
            seen["users"],
            json!([{"id": ada.account.id, "name": "Ada", "admin": true}, {"id": kim.id, "name": "Kim", "admin": false, "avatar": "star:red"}])
        );
        let as_kim = Person { id: kim.id, name: "Kim".into(), ..Default::default() };
        let seen = ask(&m, &as_kim).await;
        assert_eq!(seen["libraries"].as_array().unwrap().len(), 1, "only what Kim may open");
        assert_eq!(seen["users"], "WM2003", "and nobody's names");

        // A stream started for Ada's second device ends when that signs out.
        let Ok(tools) = wms_media::Tools::locate(wms_media::Locate::from_env()).await else {
            eprintln!("the rest is skipped: no FFmpeg here");
            m.stop().await;
            return;
        };
        let clip = data.join("module-data/about/clip.mkv");
        std::fs::create_dir_all(clip.parent().unwrap()).unwrap();
        let made = std::process::Command::new(&tools.ffmpeg)
            .args(["-loglevel", "error", "-nostdin", "-f", "lavfi", "-i", "testsrc=size=160x120:rate=25:duration=6"])
            .args(["-an", "-c:v", "mpeg2video"])
            .arg(&clip)
            .status()
            .unwrap();
        assert!(made.success());
        let sessions = hls::Sessions::new(hls::Config::new(tools.ffmpeg.clone(), dir.path().join("t")));
        m.set_transcoding(Transcoding { tools, sessions: sessions.clone() }).unwrap();
        let tv = core.sign_in("Ada", password(), None, "TV".into(), origin).await.unwrap();
        let tv = core.viewer(&tv.token).await.unwrap().unwrap();
        let h = m.host_client_in("about", as_ada, tv.session).unwrap();
        let ask = TranscodeRequest { input: Some("clip.mkv".into()), ..Default::default() };
        let id = h.transcode(&ask).await.unwrap().session.unwrap();
        let who = Watcher::Session { account: ada.account.id, session: tv.session };
        assert!(m.transcode_file(&id, "index.m3u8", who).await.is_ok());
        core.sign_out(&ada, tv.session).await.unwrap();
        for _ in 0..200 {
            if sessions.get(&id).is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(sessions.get(&id).is_none(), "the stream ended with the sign-in");
        assert_eq!(m.transcode_file(&id, "index.m3u8", who).await.unwrap_err().status, 404);
        m.stop().await;
    }
}
