// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server gives its modules: answers about itself, news of what happened, and FFmpeg to transcode with.

use std::{net::SocketAddr, sync::Arc};

use wms_config::Config;
use wms_core::{Core, Happened, Limits, MediaKind, Showing, ratings::age_for};
use wms_diag::pace::{MachineClass, Pace};
use wms_modules::{
    Answer, ModuleProblem, Modules, Person, Server, Transcoding,
    host_api::{ActivityPut, Library, RatingValue, ServerInfo, User},
};
use wms_play::hls;

/// The server, as its modules ask it.
struct ForModules {
    core: Core,
    /// Where it listens.
    listen: SocketAddr,
    /// The address its owner gives out, when they set one.
    public_url: Option<String>,
}

/// The server, for [`Modules::set_server`].
pub fn server(core: Core, listen: SocketAddr, public_url: Option<String>) -> Arc<dyn Server> {
    Arc::new(ForModules { core, listen, public_url })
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

impl Server for ForModules {
    fn libraries(&self, person: Option<i64>) -> Answer<'_, Vec<Library>> {
        Box::pin(async move {
            let limits = match person {
                Some(id) => self.core.account_for_server(id).await.map_err(problem)?.1,
                None => Limits::default(),
            };
            let all = self.core.libraries_for_server().await.map_err(problem)?;
            let seen = all.into_iter().filter(|l| limits.allows_library(l.id));
            Ok(seen.map(|l| Library { id: l.id.to_string(), name: l.name, kind: l.kind.word().into() }).collect())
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
            Ok(ServerInfo { address, name, version: env!("CARGO_PKG_VERSION").into() })
        })
    }

    fn person(&self, id: i64) -> Answer<'_, Person> {
        Box::pin(async move {
            let (account, limits) = self.core.account_for_server(id).await.map_err(problem)?;
            Ok(wms_http::module_person(&account, &limits))
        })
    }

    fn ratings_allowed(&self, person: i64, ratings: Vec<RatingValue>) -> Answer<'_, Vec<bool>> {
        Box::pin(async move {
            let (_, limits) = self.core.account_for_server(person).await.map_err(problem)?;
            Ok(ratings.iter().map(|r| rating_allowed(&limits, r)).collect())
        })
    }

    fn playing(&self) -> usize {
        self.core.playing_now()
    }

    fn activity(&self, module: &str, key: &str, now: Option<ActivityPut>) {
        self.core.show_task(&format!("module.{module}.{key}"), now.map(showing));
    }

    fn activity_failed(&self, module: &str, key: &str, why: &str) {
        let (core, kind, why) = (self.core.clone(), format!("module.{module}.{key}"), why.to_owned());
        tokio::spawn(async move {
            if let Err(error) = core.shown_task_failed(&kind, why).await {
                tracing::error!(%error, kind, "that a module's work broke off couldn't be kept");
            }
        });
    }
}

/// Whether limits allow a rating. A television rating is held to the limit for episodes, a film's to the one for films,
/// and a plain age to the one for everything. A rating nobody knows counts as none.
fn rating_allowed(limits: &Limits, r: &RatingValue) -> bool {
    let kind = match r.system.as_str() {
        "us-tv" => MediaKind::Tv,
        "mpaa" => MediaKind::Film,
        _ => MediaKind::Other,
    };
    limits.ages_for(kind).is_none_or(|l| l.allows(age_for(&r.value, Some("US"))))
}

/// What a module shows on the Tasks page, as the core shows it.
fn showing(a: ActivityPut) -> Showing {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "it's held to 0 to 100")]
    let percent = |p: f64| (p * 100.0).round().clamp(0.0, 100.0) as u8;
    Showing { title: a.title, percent: a.progress.map(percent), detail: a.detail }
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

/// Finds FFmpeg and gives the modules the HLS engine, in the background: asking FFmpeg what it can do takes a while on
/// a slow computer, and the server doesn't wait for it. Without FFmpeg modules can't transcode, and the log says why.
pub fn transcoding(modules: Modules, config: &Config, pace: Pace) {
    let locate = wms_media::Locate {
        ffmpeg: config.ffmpeg.clone(),
        ffprobe: config.ffprobe.clone(),
        ..wms_media::Locate::from_env()
    };
    let (root, most) = (config.transcode_dir.clone(), config.max_transcodes);
    tokio::spawn(async move {
        let tools = match wms_media::Tools::locate(locate).await {
            Ok(t) => t,
            Err(error) => {
                tracing::warn!(%error, "modules can't transcode");
                return;
            }
        };
        let mut setup = hls::Config::new(tools.ffmpeg.clone(), root);
        setup.max_transcodes = usize::try_from(most).unwrap_or(hls::DEFAULT_MAX_TRANSCODES);
        setup.readrate_burst = hls::readrate_burst_supported(&tools.ffmpeg).await;
        setup.small_machine = Arc::new(move || pace.class() != MachineClass::Roomy);
        let sessions = hls::Sessions::new(setup);
        if let Err(error) = modules.set_transcoding(Transcoding { tools, sessions }) {
            tracing::error!(%error, "modules can't transcode");
        }
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "../../wms-modules/tests/support/mod.rs"]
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
    use wms_modules::{
        Watcher,
        host_api::{RatingsAllowedRequest, TranscodeRequest},
    };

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
        let m = Modules::open_running(db.clone(), &data, "0.10.0-alpha", Some(command)).await.unwrap();
        let core = Core::new(db).await.unwrap();
        listen(&core, &m);
        let at: SocketAddr = "192.168.1.20:9797".parse().unwrap();
        m.set_server(server(core.clone(), at, None)).unwrap();

        // People, libraries, and a child who may open one of them.
        let origin = Origin { address: IpAddr::V4(Ipv4Addr::LOCALHOST), here: true, home: true };
        let password = || Some("a long password".to_owned());
        let ada = core
            .create_first_account(
                "Ada",
                "a long password".into(),
                "tests".into(),
                Some(core.setup_code()),
                origin.address,
            )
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
        m.install(&package(dir.path(), &manifest("about", &asks, json!({})), &[])).await.unwrap();
        m.set("about", true, asks.iter().map(|(c, _)| (*c).into()).collect()).await.unwrap();

        let as_ada = Person { id: ada.account.id, name: "Ada".into(), admin: true, ..Default::default() };
        let seen = ask(&m, &as_ada).await;
        assert_eq!(
            seen["server"],
            json!({"address": "http://192.168.1.20:9797", "name": "WittyMediaServer", "version": env!("CARGO_PKG_VERSION")})
        );
        assert_eq!(seen["libraries"].as_array().unwrap().len(), 2);
        assert_eq!(seen["libraries"][0], json!({"id": home.id.to_string(), "name": "Home", "kind": "videos"}));
        assert_eq!(
            seen["users"],
            json!([{"id": ada.account.id, "name": "Ada", "admin": true}, {"id": kim.id, "name": "Kim", "admin": false, "avatar": "star:red"}])
        );
        // What a programme's rating means for each of them.
        let mut limits = core.limits(&ada, kim.id).await.unwrap();
        limits.ages = Some(wms_core::AgeLimit { age: 10, unrated: false });
        limits.kinds.film = Some(wms_core::AgeLimit { age: 13, unrated: true });
        core.set_limits(&ada, kim.id, limits).await.unwrap();
        let rating = |system: &str, value: &str| RatingValue { system: system.into(), value: value.into() };
        let ratings = [
            ("us-tv", "TV-PG"),
            ("us-tv", "TV-14"),
            ("us-tv", ""),
            ("mpaa", "PG-13"),
            ("mpaa", "R"),
            ("age", "10"),
            ("age", "12"),
        ];
        let body = RatingsAllowedRequest { person: kim.id, ratings: ratings.map(|(s, v)| rating(s, v)).to_vec() };
        let h = m.host_client("about", None).unwrap();
        let said = h.ratings_allowed(&body).await.unwrap().allowed;
        assert_eq!(said, [true, false, false, true, false, true, false]);
        let said = h.ratings_allowed(&RatingsAllowedRequest { person: ada.account.id, ..body.clone() }).await.unwrap();
        assert_eq!(said.allowed, [true; 7], "no limits");
        assert_eq!(h.ratings_allowed(&RatingsAllowedRequest { person: 99, ..body }).await.unwrap_err().status, 404);
        let odd = RatingsAllowedRequest { person: kim.id, ratings: vec![rating("stars", "5")] };
        assert_eq!(h.ratings_allowed(&odd).await.unwrap_err().status, 400);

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
