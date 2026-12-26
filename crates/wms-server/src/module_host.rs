// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server gives its modules: answers about itself, and news of what happened.

use std::{future::Future, net::SocketAddr, pin::Pin, sync::Arc};

use serde::{Serialize, de::DeserializeOwned};

use wms_config::Config;
use wms_core::{Core, Feature, Happened, Limits, MediaKind, Playing, Showing, TaskState};
use wms_diag::service::{self as diag, Diag};
use wms_modules::{
    Answer, Cancel, ChannelKind, LibraryFolders, ModuleProblem, Modules, Person, Play, Server,
    host_api::{
        ActivityPut, Library, PlayStartKind, RatingValue, ServerInfo, StatsAccess, StatsCatalog, StatsDrives,
        StatsHistory, StatsNow, StatsReport, StatsReportLibrary, TaskPatchState, User, events,
    },
};

use crate::library_host::{item_counts, told_library};

/// The server, as its modules ask it.
struct ForModules {
    core: Core,
    db: wms_core::Db,
    /// Where it listens.
    listen: SocketAddr,
    /// The address its owner gives out, when they set one.
    public_url: Option<String>,
    library: wms_library::Library,
    /// The statistics, when they could start.
    diag: Option<Diag>,
}

/// The server, for [`Modules::set_server`].
pub fn server(
    core: Core,
    db: wms_core::Db,
    library: wms_library::Library,
    listen: SocketAddr,
    public_url: Option<String>,
    diag: Option<Diag>,
) -> Arc<dyn Server> {
    Arc::new(ForModules { core, db, library, listen, public_url, diag })
}

/// What went wrong in the core, as a module is told it.
pub(crate) fn problem(e: wms_core::Error) -> ModuleProblem {
    match e {
        wms_core::Error::NotFound => ModuleProblem::new(404, "WM4001", "It isn't there", "there is no such person"),
        other => {
            tracing::error!(error = %other, "the server couldn't answer a module");
            ModuleProblem::new(
                500,
                "WM3004",
                "The server couldn't do that. Try again, or check Settings, Logs.",
                "the server couldn't read it",
            )
        }
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The library couldn't be read.
pub(crate) fn unread(error: wms_library::Error) -> ModuleProblem {
    tracing::error!(%error, "the library couldn't answer a module");
    ModuleProblem::new(
        500,
        "WM3004",
        "The server couldn't do that. Try again, or check Settings, Logs.",
        "the library couldn't be read",
    )
}

/// A play of a module's, as the core counts it.
struct Counted(Playing);

impl Play for Counted {
    fn goes_on(&self) {
        self.0.sent();
    }

    fn ended(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(self.0.ended())
    }
}

fn refused(code: &str, title: &str, why: &str) -> ModuleProblem {
    ModuleProblem::new(403, code, title, why)
}

/// What the statistics say, as the Host API's type: both sides use the same words.
fn same<T: DeserializeOwned>(view: impl Serialize) -> Result<T, ModuleProblem> {
    serde_json::to_value(view).and_then(serde_json::from_value).map_err(|error| {
        tracing::error!(%error, "the statistics don't fit what modules are told");
        ModuleProblem::new(
            500,
            "WM3004",
            "The server couldn't do that. Try again, or check Settings, Logs.",
            "the statistics couldn't be written",
        )
    })
}

impl ForModules {
    fn diag(&self) -> Result<&Diag, ModuleProblem> {
        self.diag.as_ref().ok_or_else(|| {
            ModuleProblem::new(503, "WM5004", "There are no statistics", "this server couldn't start them")
        })
    }

    /// The libraries a person may open, and with `full` the server's upkeep.
    async fn report(&self, person: i64, full: bool) -> Result<StatsReport, ModuleProblem> {
        let (_, limits) = self.core.account_for_server(person).await.map_err(problem)?;
        let sizes = self.library.sizes().await.map_err(unread)?;
        let all = self.core.libraries_for_server().await.map_err(problem)?;
        let one = |l: wms_core::Library| {
            let size = sizes.get(&l.id).copied().unwrap_or_default();
            StatsReportLibrary {
                id: l.id,
                name: l.name,
                r#type: l.kind.word().into(),
                items: size.titles,
                bytes: size.bytes,
                missing: size.missing,
                last_scan_at: None,
            }
        };
        let libraries = all.into_iter().filter(|l| limits.allows_library(l.id)).map(one).collect();
        let mut report = StatsReport { generated_at: now(), libraries, ..Default::default() };
        if full {
            let upkeep = self.diag()?.upkeep(false).await;
            report.database = Some(same(upkeep.database)?);
            report.caches = same(upkeep.caches)?;
            report.logs = same(upkeep.logs)?;
        }
        Ok(report)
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
                id: a.id.to_string(),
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
            let logo_consent = self.library.logo_rows().agreed().await;
            Ok(ServerInfo { address, name, version: env!("CARGO_PKG_VERSION").into(), logo_consent })
        })
    }

    fn person(&self, id: i64) -> Answer<'_, Person> {
        Box::pin(async move {
            let (account, limits) = self.core.account_for_server(id).await.map_err(problem)?;
            Ok(wms_http::module_person(&account, &limits))
        })
    }

    fn items_allowed(&self, person: i64, items: Vec<String>) -> Answer<'_, Vec<bool>> {
        Box::pin(async move {
            let (_, limits) = self.core.account_for_server(person).await.map_err(problem)?;
            // No item has a number below 1, so what isn't a number is one that isn't there.
            let ids = items.iter().map(|i| i.parse().unwrap_or(-1)).collect();
            self.library.allowed(&limits, ids).await.map_err(unread)
        })
    }

    fn ratings_allowed(&self, person: i64, ratings: Vec<RatingValue>) -> Answer<'_, Vec<bool>> {
        Box::pin(async move {
            let (_, limits) = self.core.account_for_server(person).await.map_err(problem)?;
            Ok(ratings.iter().map(|r| limits.allows_rating(&r.system, &r.value)).collect())
        })
    }

    fn unrated_allowed(&self, person: i64, kind: PlayStartKind) -> Answer<'_, bool> {
        Box::pin(async move {
            let (_, limits) = self.core.account_for_server(person).await.map_err(problem)?;
            let kinds: &[MediaKind] = match kind {
                PlayStartKind::Music => &[MediaKind::Music],
                // It may be either: nobody says which.
                PlayStartKind::Video => &[MediaKind::Film, MediaKind::Tv],
                PlayStartKind::Game => &[MediaKind::Game],
                PlayStartKind::Read => &[MediaKind::Book],
            };
            Ok(kinds.iter().all(|k| limits.allows_outside(*k, None, &[])))
        })
    }

    fn channel_allowed(&self, person: i64, channel: ChannelKind) -> Answer<'_, bool> {
        Box::pin(async move {
            let (_, limits) = self.core.account_for_server(person).await.map_err(problem)?;
            Ok(limits.allows_channels(channel == ChannelKind::Tuner))
        })
    }

    fn time_left(&self, person: i64) -> Answer<'_, ()> {
        Box::pin(async move {
            let (account, limits) = self.core.account_for_server(person).await.map_err(problem)?;
            match self.core.may_play_for(account.id, &limits).await {
                Ok(()) => Ok(()),
                Err(wms_core::Error::ScreenTime(v)) => Err(refused("WM4012", "Screen time is used up", v.message())),
                Err(e) => Err(problem(e)),
            }
        })
    }

    fn library_folders(&self) -> Answer<'_, Vec<LibraryFolders>> {
        Box::pin(async move {
            let all = self.core.libraries_for_server().await.map_err(problem)?;
            let told =
                |l: wms_core::Library| LibraryFolders { id: l.id, kind: l.kind.word().into(), folders: l.folders };
            Ok(all.into_iter().map(told).collect())
        })
    }

    fn play(&self, person: i64, kind: PlayStartKind) -> Answer<'_, Arc<dyn Play>> {
        Box::pin(async move {
            let (account, limits) = self.core.account_for_server(person).await.map_err(problem)?;
            if !self.core.is_signed_in(account.id).await.map_err(problem)? {
                return Err(refused("WM4014", "The person is signed out", "they aren't signed in anywhere"));
            }
            if kind == PlayStartKind::Game && !limits.can(Feature::Games) {
                return Err(refused("WM4013", "That kind of play is off", "games are turned off for this person"));
            }
            match self.core.start_playing_for(account.id, &limits).await {
                Ok(p) => Ok(Arc::new(Counted(p)) as Arc<dyn Play>),
                Err(wms_core::Error::ScreenTime(v)) => Err(refused("WM4012", "Screen time is used up", v.message())),
                Err(e) => Err(problem(e)),
            }
        })
    }

    fn stats_access(&self, person: i64) -> Answer<'_, StatsAccess> {
        Box::pin(async move {
            let (account, _) = self.core.account_for_server(person).await.map_err(problem)?;
            let full = account.role == wms_core::Role::Admin;
            Ok(StatsAccess { visible: self.diag()?.may_see(full, account.role.is_adult()).await, full })
        })
    }

    fn stats_catalog(&self, full: bool) -> Answer<'_, StatsCatalog> {
        Box::pin(async move {
            let mut view = serde_json::to_value(self.diag()?.catalog(full).await).unwrap_or_default();
            // Whose it is, the module host fills in.
            view["access"] = serde_json::json!({ "visible": true, "full": full });
            same(view)
        })
    }

    fn stats_now(&self, full: bool, sections: Vec<String>) -> Answer<'_, StatsNow> {
        Box::pin(async move {
            let name = if full { Some(self.core.settings().await.map_err(problem)?.server_name) } else { None };
            let asked: Vec<&str> = sections.iter().map(String::as_str).collect();
            let mut view = self.diag()?.now(full, &asked, name).await;
            // Lists are there even when they're empty; and a server without a garbage collector has nothing to say of
            // one.
            for list in ["gpu", "disks", "volumes", "net", "modules", "streams", "games"] {
                if view[list].is_null() {
                    view[list] = serde_json::json!([]);
                }
            }
            if let Some(p) = view.get_mut("process").and_then(serde_json::Value::as_object_mut) {
                for none in ["heapAlloc", "heapSys", "goroutines", "gcPauseMs", "numGC"] {
                    p.entry(none).or_insert(0.into());
                }
            }
            same(view)
        })
    }

    fn stats_history(&self, range: String, series: Vec<String>) -> Answer<'_, StatsHistory> {
        Box::pin(async move {
            let h = self.diag()?.history(&range, &series).await.map_err(|e| match e {
                diag::Error::Invalid { .. } => ModuleProblem::mismatch(e.to_string()),
                other => {
                    tracing::error!(error = %other, "the statistics' history couldn't be read");
                    ModuleProblem::new(
                        500,
                        "WM3004",
                        "The server couldn't do that. Try again, or check Settings, Logs.",
                        "the history couldn't be read",
                    )
                }
            })?;
            let mut out =
                StatsHistory { from: h.from, to: h.to, step_sec: h.step_sec, times: h.times, ..Default::default() };
            for s in h.series {
                if let Some(peak) = s.peak {
                    out.peak.insert(s.name.clone(), peak);
                }
                out.series.insert(s.name, s.values);
            }
            Ok(out)
        })
    }

    fn stats_drives(&self) -> Answer<'_, StatsDrives> {
        Box::pin(async move { same(serde_json::json!({ "drives": self.diag()?.drives().await })) })
    }

    fn stats_report(&self, person: i64, full: bool) -> Answer<'_, StatsReport> {
        Box::pin(async move { self.report(person, full).await })
    }

    fn playing(&self) -> usize {
        self.core.playing_now()
    }

    fn activity(&self, module: &str, key: &str, now: Option<ActivityPut>) {
        self.core.show_task(&format!("module.{module}.{key}"), now.map(showing));
    }

    fn task(&self, module: &str, id: &str, now: ActivityPut, cancel: Option<Cancel>) {
        let kind = format!("module.{module}.task/{id}");
        self.core.show_task(&kind, Some(showing(now)));
        self.core.shown_task_cancel(&kind, cancel);
    }

    fn task_ended(&self, module: &str, id: &str, how: TaskPatchState, result: Option<String>) {
        let (core, kind) = (self.core.clone(), format!("module.{module}.task/{id}"));
        let state = match how {
            TaskPatchState::Failed => TaskState::Failed,
            TaskPatchState::Cancelled => TaskState::Cancelled,
            _ => TaskState::Done,
        };
        tokio::spawn(async move {
            if let Err(error) = core.shown_task_ended(&kind, state, result).await {
                tracing::error!(%error, kind, "how a module's task ended couldn't be kept");
            }
        });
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
        Happened::AccountChanged(id) | Happened::LendingEnded { account: id, .. } => m.person_changed(*id),
        // Whose they are and nothing more: a module that needs to know what they are now asks.
        Happened::LimitsChanged(id) => {
            m.publish(events::USER_LIMITS_CHANGED, serde_json::json!({ "user": id.to_string() }));
        }
        Happened::AccountDeleted(id) => m.publish("user.deleted", serde_json::json!({ "user": id.to_string() })),
        Happened::SessionEnded(session) => {
            let (m, session) = (m.clone(), *session);
            tokio::spawn(async move { m.session_ended(session).await });
        }
        Happened::LibraryRemoved { id, kind } => {
            m.publish("library.removed", serde_json::json!({ "library": id.to_string(), "kind": kind.word() }));
            m.libraries_changed();
        }
        Happened::Playing(n) => m.publish("activity.changed", serde_json::json!({ "playing": n })),
        Happened::LowPower(on) => m.set_low_power(*on),
    });
}

/// Where to look for FFmpeg.
pub fn locate(config: &Config) -> wms_media::Locate {
    let found = crate::ffmpeg(config.ffmpeg.as_deref());
    wms_media::Locate { ffprobe: config.ffprobe.clone().or(found.ffprobe.clone()), ..found }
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
    use wms_modules::{
        Transcoding, Watcher,
        host_api::{
            AllowedRequest, GetItemParams, HistoryPut, ItemPatch, ItemPatchKind, LibraryEntry, LibraryNew,
            LibraryRename, ListFacetsParams, ListItemsParams, ListStoreParams, PlayRoute, PlayStart, PutStoreParams,
            RatingValue, RatingsAllowedRequest, ReadItemFileParams, StorePut, TranscodeRequest,
        },
    };
    use wms_play::hls;

    /// From the server's own computer.
    fn home() -> Origin {
        let address = IpAddr::V4(Ipv4Addr::LOCALHOST);
        Origin { address, here: true, home: true, secure: false, proxied: false }
    }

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
        /// Keeps each event it hears, as `got/<type>/<id>`.
        async fn record(cx: Cx, e: witty_api::module::Event) -> Result<(), Problem> {
            let key = format!("got/{}/{}", e.r#type, e.id);
            cx.host().put_store(&key, &PutStoreParams::default(), &StorePut { value: e.data }).await?;
            Ok(())
        }
        let module = Module::new().routes(Router::new().route("/hello", get(about)));
        let _ = module.event(events::USER_LIMITS_CHANGED, record).run().await;
    }

    async fn ask(m: &Modules, person: &Person) -> Value {
        let r = axum::http::Request::builder().uri("/hello").body(axum::body::Body::empty()).unwrap();
        let a = m.request("about", Some(person.clone()), Some(1), r).await.unwrap();
        assert_eq!(a.status(), 200);
        serde_json::from_slice(&axum::body::to_bytes(a.into_body(), 1 << 20).await.unwrap()).unwrap()
    }

    /// Modules that run this test program. It isn't the server, so it can't put them in their box.
    fn setup(command: Vec<String>) -> wms_modules::Setup {
        wms_modules::Setup { command: Some(command), ..Default::default() }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_module_asks_the_real_server_and_its_streams_end_with_the_sign_in() {
        let dir = tempfile::tempdir().unwrap();
        let (data, media) = (dir.path().join("data"), dir.path().join("media"));
        std::fs::create_dir_all(&media).unwrap();
        let db = wms_core::Db::open(&data).unwrap();
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let command = [&exe, "--exact", "module_host::tests::child", "--nocapture"].map(Into::into).to_vec();
        let m = Modules::open_with(db.clone(), &data, "0.10.0-alpha", setup(command)).await.unwrap();
        let core = Core::new(db.clone()).await.unwrap();
        let library = wms_library::Library::start(db.clone(), core.clone()).await.unwrap();
        listen(&core, &m);
        let at: SocketAddr = "192.168.1.20:9797".parse().unwrap();
        m.set_server(server(core.clone(), db, library, at, None, None)).unwrap();

        // People, libraries, and a child who may open one of them.
        let origin = home();
        let password = || Some("a long password".to_owned());
        let ada = core
            .create_first_account("Ada", "a long password".into(), "tests".into(), Some(core.setup_code()), origin)
            .await
            .unwrap();
        let ada = core.viewer(&ada.token).await.unwrap().unwrap();
        core.finish_first_run("0.10.0").await.unwrap();
        let kim = core.create_account(&ada, "Kim", Role::Kids, None, Some("star:red".into())).await.unwrap();
        let folder = || vec![media.to_string_lossy().into_owned()];
        let draft = |name: &str| LibraryDraft { name: name.into(), kind: LibraryKind::Videos, folders: folder() };
        let (home, _) =
            (core.create_library(draft("Home")).await.unwrap(), core.create_library(draft("Work")).await.unwrap());
        let mut limits = core.limits(&ada, kim.id).await.unwrap();
        limits.libraries = Some([home.id].into());
        core.set_limits(&ada, kim.id, limits).await.unwrap();

        let asks = [
            ("library.read", false),
            ("users.read", false),
            ("transcode", false),
            ("data", false),
            ("sessions", false),
        ];
        m.install_trusted(
            &package(dir.path(), &manifest("about", &asks, json!({})), &[]),
            &wms_modules::Actor::default(),
        )
        .await
        .unwrap();
        m.set("about", true, asks.iter().map(|(c, _)| (*c).into()).collect(), &wms_modules::Actor::default())
            .await
            .unwrap();

        let as_ada = Person { id: ada.account.id.to_string(), name: "Ada".into(), admin: true, ..Default::default() };
        let seen = ask(&m, &as_ada).await;
        assert_eq!(
            seen["server"],
            json!({"address": "http://192.168.1.20:9797", "name": "WittyMediaServer", "version": env!("CARGO_PKG_VERSION"), "logoConsent": false})
        );
        assert_eq!(seen["libraries"].as_array().unwrap().len(), 2);
        let first = &seen["libraries"][0];
        assert_eq!(
            [&first["id"], &first["name"], &first["kind"], &first["itemCount"], &first["scanning"], &first["readNfo"]],
            [&json!(home.id.to_string()), &json!("Home"), &json!("videos"), &json!(0), &json!(false), &json!(false)]
        );
        assert_ne!(first["createdAt"], "1970-01-01T00:00:00Z");
        assert!(first.get("paths").is_none_or(|p| p == &json!([])), "it can't change them, so not where they are");
        assert_eq!(
            seen["users"],
            json!([{"id": ada.account.id.to_string(), "name": "Ada", "admin": true}, {"id": kim.id.to_string(), "name": "Kim", "admin": false, "avatar": "star:red"}])
        );
        let as_kim = Person { id: kim.id.to_string(), name: "Kim".into(), ..Default::default() };
        let seen = ask(&m, &as_kim).await;
        assert_eq!(seen["libraries"].as_array().unwrap().len(), 1, "only what Kim may open");
        assert_eq!(seen["users"], "WM2003", "and nobody's names");

        // What Kim may see and play follows the limits as they are now.
        let h = m.host_client("about", None).unwrap();
        let mut limits = core.limits(&ada, kim.id).await.unwrap();
        limits.ages = Some(wms_core::AgeLimit { age: 12, unrated: false });
        limits.off = [Feature::Games].into();
        // A new kids' account has a bedtime, and this has to pass at any hour.
        limits.time = None;
        core.set_limits(&ada, kim.id, limits).await.unwrap();
        let rating = |system: &str, value: &str| RatingValue { system: system.into(), value: value.into() };
        let ratings = vec![
            rating("mpaa", "PG"),
            rating("mpaa", "R"),
            rating("us-tv", "unheard of"),
            rating("us-tv", "TV-14"),
            rating("age", "10"),
            rating("age", "14"),
        ];
        let asked = RatingsAllowedRequest { person: kim.id.to_string(), ratings: ratings.clone() };
        assert_eq!(h.ratings_allowed(&asked).await.unwrap().allowed, [true, false, false, false, true, false]);
        let asked = RatingsAllowedRequest { person: ada.account.id.to_string(), ratings };
        assert_eq!(h.ratings_allowed(&asked).await.unwrap().allowed, [true; 6], "no limits");
        let play = |kind| PlayStart { kind, item: None, title: "Blocks".into(), person: kim.id.to_string() };
        let refused = async |kind| h.start_session(&play(kind)).await.unwrap_err().code;
        assert_eq!(refused(PlayStartKind::Video).await, "WM4014", "Kim isn't signed in anywhere");
        core.sign_in("Kim", None, None, "Tablet".into(), origin).await.unwrap();
        assert_eq!(refused(PlayStartKind::Game).await, "WM4013");
        let film = h.start_session(&play(PlayStartKind::Video)).await.unwrap().session;
        assert_eq!(h.get_activity().await.unwrap().playing, 1);
        h.end_session(&film).await.unwrap();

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

    #[tokio::test(flavor = "multi_thread")]
    async fn a_module_that_listens_hears_whose_limits_changed() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let db = wms_core::Db::open(&data).unwrap();
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let command = [&exe, "--exact", "module_host::tests::child", "--nocapture"].map(Into::into).to_vec();
        let m = Modules::open_with(db.clone(), &data, "0.10.0-alpha", setup(command)).await.unwrap();
        let core = Core::new(db.clone()).await.unwrap();
        listen(&core, &m);
        let code = Some(core.setup_code());
        let ada =
            core.create_first_account("Ada", "a long password".into(), "tests".into(), code, home()).await.unwrap();
        let ada = core.viewer(&ada.token).await.unwrap().unwrap();
        core.finish_first_run("0.10.0").await.unwrap();
        let kim = core.create_account(&ada, "Kim", Role::Kids, None, None).await.unwrap();
        // One that listens, one that doesn't say it does, and one that may not know people.
        let hears = json!({"events": {"subscribe": [{"type": events::USER_LIMITS_CHANGED, "wake": true}]}});
        for (id, asks, more) in [
            ("ear", vec!["store", "users.read"], hears.clone()),
            ("deaf", vec!["store", "users.read"], json!({})),
            ("shy", vec!["store"], hears),
        ] {
            let by = wms_modules::Actor::default();
            let asked: Vec<_> = asks.iter().map(|a| (*a, false)).collect();
            m.install_trusted(&package(dir.path(), &manifest(id, &asked, more), &[]), &by).await.unwrap();
            m.set(id, true, asks.iter().map(|a| (*a).into()).collect(), &by).await.unwrap();
        }
        let heard = async |id: &str| -> Vec<Value> {
            let q = ListStoreParams { prefix: Some("got/".into()), cursor: None };
            let all = m.host_client(id, None).unwrap().list_store(&q).await.unwrap().entries;
            all.into_iter().map(|e| e.value).collect()
        };
        // Each way they change is told once: the limits, and the modules' own switches, another module's here.
        let mut limits = core.limits(&ada, kim.id).await.unwrap();
        limits.off.insert(Feature::Games);
        core.set_limits(&ada, kim.id, limits).await.unwrap();
        core.set_module_switches(&ada, kim.id, vec![("other.shop".into(), true)]).await.unwrap();
        for _ in 0..200 {
            if heard("ear").await.len() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // Long enough for one that is told twice.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let whose = json!({"user": kim.id.to_string()});
        assert_eq!(heard("ear").await, [whose.clone(), whose], "whose they are, and nothing else");
        assert!(heard("deaf").await.is_empty() && heard("shy").await.is_empty());
        m.stop().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_module_fills_the_library_it_holds_and_reads_what_its_person_may_see() {
        let dir = tempfile::tempdir().unwrap();
        let (data, media) = (dir.path().join("data"), dir.path().join("media"));
        std::fs::create_dir_all(&media).unwrap();
        let db = wms_core::Db::open(&data).unwrap();
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let command = [&exe, "--exact", "module_host::tests::child", "--nocapture"].map(Into::into).to_vec();
        let m = Modules::open_with(db.clone(), &data, "0.10.0-alpha", setup(command)).await.unwrap();
        let core = Core::new(db.clone()).await.unwrap();
        let library = wms_library::Library::start(db.clone(), core.clone()).await.unwrap();
        listen(&core, &m);
        let pictures = data.join("module-pictures");
        let shown = library.clone();
        let shelves =
            Arc::new(crate::library_host::Shelves::new(core.clone(), db.clone(), library.clone(), pictures.clone()));
        m.set_library(shelves.clone()).unwrap();
        m.set_catalogue(shelves).unwrap();
        m.set_server(server(core.clone(), db.clone(), library, "127.0.0.1:9797".parse().unwrap(), None, None)).unwrap();
        let code = Some(core.setup_code());
        let ada =
            core.create_first_account("Ada", "a long password".into(), "tests".into(), code, home()).await.unwrap();
        let ada = core.viewer(&ada.token).await.unwrap().unwrap();
        core.finish_first_run("0.10.0").await.unwrap();
        let kim = core.create_account(&ada, "Kim", Role::Kids, None, None).await.unwrap();

        let asks = ["library.read", "library.write", "history.read", "history.write", "media.read"];
        for id in ["shelf", "other"] {
            let asks = asks.map(|a| (a, false));
            m.install_trusted(
                &package(dir.path(), &manifest(id, &asks, json!({})), &[]),
                &wms_modules::Actor::default(),
            )
            .await
            .unwrap();
            m.set(id, true, asks.iter().map(|(c, _)| (*c).into()).collect(), &wms_modules::Actor::default())
                .await
                .unwrap();
        }
        let h = m.host_client("shelf", None).unwrap();
        let other = m.host_client("other", None).unwrap();
        let code = |p: Problem| p.code;

        // A library of the module's own: it fills it, and nobody else does.
        let new = |kind: &str| LibraryNew { name: " Breaks ".into(), kind: kind.into(), folder: None };
        assert_eq!(h.create_library(&new("moonbeams")).await.map_err(code).unwrap_err(), "WM3002");
        let made = h.create_library(&new("commercials")).await.unwrap();
        assert_eq!((made.name.as_str(), made.kind.as_str()), ("Breaks", "commercials"));
        let entry = |n: u32, title: &str| LibraryEntry {
            path: format!("shelf://{n}"),
            kind: "commercial".into(),
            title: title.into(),
            tags: vec!["short".into()],
            fields: [("shelf.n".to_owned(), json!(n))].into(),
            ..Default::default()
        };
        let first = h.put_library_items(&made.id, &vec![entry(1, "Soap"), entry(2, "Tea")]).await.unwrap();
        let again = h.put_library_items(&made.id, &vec![entry(3, "Bread"), entry(2, "Green tea")]).await.unwrap();
        assert_eq!(again[1].id, first[1].id, "the same item, by its path");
        for wrong in [
            LibraryEntry { path: "https://example.org/1".into(), ..entry(4, "Web") },
            LibraryEntry { fields: [("other.n".to_owned(), json!(1))].into(), ..entry(4, "Fields") },
            entry(5, " "),
        ] {
            assert_eq!(h.put_library_items(&made.id, &vec![wrong]).await.map_err(code).unwrap_err(), "WM3002");
        }
        let filed = LibraryEntry { file: Some("a.bin".into()), ..entry(4, "Filed") };
        assert_eq!(h.put_library_items(&made.id, &vec![filed]).await.map_err(code).unwrap_err(), "WM4059");
        assert_eq!(other.put_library_items(&made.id, &vec![]).await.map_err(code).unwrap_err(), "WM4009");
        assert_eq!(h.put_library_items("9999", &vec![]).await.map_err(code).unwrap_err(), "WM4001");

        let mine = h.list_libraries().await.unwrap().libraries;
        assert_eq!(mine.iter().map(|l| (l.name.as_str(), l.item_count)).collect::<Vec<_>>(), [("Breaks", 2)]);
        let folder = LibraryNew { folder: Some(true), ..new("commercials") };
        let roomed = h.create_library(&folder).await.unwrap();
        assert!(roomed.paths.is_empty(), "a module is told no paths");
        h.delete_library(&roomed.id).await.unwrap();

        // What is listed, page by page, searched, and in the order asked.
        let all = ListItemsParams { library: Some(made.id.clone()), limit: Some(1), ..Default::default() };
        let page = h.list_items(&all).await.unwrap();
        let next = h.list_items(&ListItemsParams { cursor: page.next.clone(), ..all.clone() }).await.unwrap();
        assert_eq!((page.items[0].title.as_str(), next.items[0].title.as_str()), ("Green tea", "Bread"));
        assert_eq!(next.next, None);
        let titles = async |q: ListItemsParams| -> Vec<String> {
            h.list_items(&q).await.unwrap().items.into_iter().map(|i| i.title).collect()
        };
        assert_eq!(titles(ListItemsParams { q: Some("gre".into()), ..Default::default() }).await, ["Green tea"]);
        assert!(titles(ListItemsParams { q: Some("soap".into()), ..Default::default() }).await.is_empty(), "it went");
        let ids = Some(format!("{},9999,{}", again[0].id, again[1].id));
        assert_eq!(titles(ListItemsParams { ids, ..Default::default() }).await, ["Bread", "Green tea"]);

        // Whose an item is, and only a module's own, by its own word for them.
        assert_eq!(page.items[0].module.as_deref(), Some("shelf"));
        let of = |m: &str| ListItemsParams { module: Some(m.into()), ..Default::default() };
        assert_eq!(titles(of("shelf")).await, ["Green tea", "Bread"]);
        assert!(titles(of("other")).await.is_empty());
        assert!(titles(ListItemsParams { module_kind: Some("spot".into()), ..of("shelf") }).await.is_empty());

        // Changes, and a picture, which every reader gets by its id.
        let tea = again[1].id.clone();
        let show = ItemPatch { kind: Some(ItemPatchKind::Show), ..Default::default() };
        assert_eq!(other.update_item(&tea, &show).await.map_err(code).unwrap_err(), "WM4009");
        assert_eq!(h.update_item(&tea, &show).await.map_err(code).unwrap_err(), "WM4064", "it never listed it");
        let patch = ItemPatch {
            year: Some(1999),
            fields: [("other.seen".to_owned(), json!(true))].into(),
            ..Default::default()
        };
        let changed = other.update_item(&tea, &patch).await.unwrap();
        assert_eq!((changed.year, changed.fields.len()), (Some(1999), 2), "each module keeps its own fields");
        let png = [&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..], b"the rest of it"].concat();
        assert_eq!(
            h.put_item_picture(&tea, "poster", "image/jpeg", png.clone()).await.map_err(code).unwrap_err(),
            "WM3002"
        );
        assert_eq!(
            other.put_item_picture(&tea, "poster", "image/png", png.clone()).await.map_err(code).unwrap_err(),
            "WM4009"
        );
        let poster = h.put_item_picture(&tea, "poster", "image/png", png.clone()).await.unwrap().id;
        h.put_item_picture(&tea, "poster", "image/png", png.clone()).await.unwrap();
        assert_eq!(std::fs::read_dir(&pictures).unwrap().count(), 1, "the same one again is kept once");
        // The data folder lies outside every library's folders, and people are shown it all the same.
        let shown = shown.item_picture(&ada, tea.parse().unwrap(), "poster").await.unwrap().unwrap();
        assert!(std::path::Path::new(&shown.location).starts_with(&pictures) && !shown.embedded);
        let item = h.get_item(&tea, &GetItemParams::default()).await.unwrap();
        assert_eq!(item.pictures.unwrap().poster.as_deref(), Some(poster.as_str()));
        let got = h.get_picture(&poster, Default::default()).await.unwrap();
        assert_eq!(got.headers()["content-type"], "image/png");
        let had = [(axum::http::header::IF_NONE_MATCH, got.headers()["etag"].clone())].into_iter().collect();
        assert_eq!(h.get_picture(&poster, had).await.unwrap_err().status, 304, "the module has it already");
        assert_eq!(axum::body::to_bytes(got.into_body(), 1 << 20).await.unwrap(), png);
        h.delete_item_picture(&tea, "poster").await.unwrap();
        assert_eq!(h.delete_item_picture(&tea, "poster").await.map_err(code).unwrap_err(), "WM4001");
        let route = |r: &str| PlayRoute { route: r.into() };
        h.set_play_route(&tea, &route("/play/breaks/shelf/2")).await.unwrap();
        assert_eq!(
            other.set_play_route(&tea, &route("/play/breaks/other/2")).await.map_err(code).unwrap_err(),
            "WM4009"
        );
        let played = h.get_item(&tea, &GetItemParams::default()).await.unwrap().play_route;
        assert_eq!(played.as_deref(), Some("/play/breaks/shelf/2"));

        // A film on disk, rated above what Kim may see.
        std::fs::write(media.join("Film.mkv"), b"0123456789").unwrap();
        let folders = vec![media.to_string_lossy().into_owned()];
        let draft = LibraryDraft { name: "Films".into(), kind: LibraryKind::Movies, folders };
        let films = core.create_library(draft).await.unwrap().id;
        let path = media.join("Film.mkv").to_string_lossy().into_owned();
        let film: i64 = db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, runtime_ms, added_at, updated_at)
                     VALUES (?1, 'movie', 'film', 'Film', 'film', 16, 10000, 1, 1)",
                    [films],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute("INSERT INTO media_files (item_id, path, size, modified) VALUES (?1, ?2, 10, 0)", (id, path))?;
                Ok::<_, wms_core::Error>(id)
            })
            .await
            .unwrap();
        let film = film.to_string();
        let mut limits = core.limits(&ada, kim.id).await.unwrap();
        limits.ages = Some(wms_core::AgeLimit { age: 12, unrated: true });
        core.set_limits(&ada, kim.id, limits).await.unwrap();
        let kims = Person { id: kim.id.to_string(), name: "Kim".into(), ..Default::default() };
        let as_kim = m.host_client("shelf", Some(kims)).unwrap();
        assert_eq!(as_kim.get_item(&film, &GetItemParams::default()).await.map_err(code).unwrap_err(), "WM4001");
        let every = as_kim.list_items(&ListItemsParams::default()).await.unwrap().items;
        assert!(every.len() == 2 && every.iter().all(|i| i.id != film), "the film isn't there for Kim");
        let whole = ReadItemFileParams::default();
        assert_eq!(
            as_kim.read_item_file(&film, 0, &whole, Default::default()).await.map_err(code).unwrap_err(),
            "WM4001"
        );
        let named = ReadItemFileParams { path: Some("Film.mkv".into()), range: Some("bytes=0-1".into()) };
        assert_eq!(
            as_kim.read_item_file(&film, 0, &named, Default::default()).await.map_err(code).unwrap_err(),
            "WM4001",
            "nor by its name, nor a part of it"
        );
        let asked = AllowedRequest { person: kim.id.to_string(), items: vec![film.clone(), tea.clone(), "x".into()] };
        assert_eq!(h.items_allowed(&asked).await.unwrap().allowed, [false, true, false]);

        // The module itself reads its bytes, a part at a time.
        let range = [("range", "bytes=2-4")].map(|(k, v)| (k.parse().unwrap(), v.parse().unwrap()));
        let part = h.read_item_file(&film, 0, &whole, range.into_iter().collect()).await.unwrap();
        assert_eq!((part.status().as_u16(), &part.headers()["content-range"]), (206, &"bytes 2-4/10".parse().unwrap()));
        assert_eq!(axum::body::to_bytes(part.into_body(), 100).await.unwrap(), "234");
        let out = ReadItemFileParams { path: Some("../Film.mkv".into()), ..Default::default() };
        assert_eq!(h.read_item_file(&film, 0, &out, Default::default()).await.map_err(code).unwrap_err(), "WM4010");
        assert_eq!(h.update_item(&film, &ItemPatch::default()).await.unwrap().title, "Film");
        assert_eq!(h.delete_item(&film).await.map_err(code).unwrap_err(), "WM4009", "not in a library it holds");

        // Who watched what: a child is asked about alone, and only for themselves.
        let to = |position, done| HistoryPut { person: kim.id.to_string(), position, done };
        assert_eq!(h.put_history(&tea, &to(None, None)).await.map_err(code).unwrap_err(), "WM3002");
        assert_eq!(h.put_history(&film, &to(Some(1.0), None)).await.map_err(code).unwrap_err(), "WM4001");
        h.put_history(&tea, &to(Some(12.5), None)).await.unwrap();
        h.put_history(&tea, &to(None, Some(true))).await.unwrap();
        let by = |who: String| GetItemParams { watched_by: Some(who), ..Default::default() };
        let both = h.get_item(&tea, &by(format!("{},{}", ada.account.id, kim.id))).await.unwrap().watched;
        let told: Vec<_> = both.iter().map(|w| (w.person.clone(), w.done, w.position)).collect();
        assert_eq!(told, [(ada.account.id.to_string(), false, None), (kim.id.to_string(), true, Some(12.5))]);
        assert_eq!(as_kim.get_item(&tea, &by(kim.id.to_string())).await.unwrap().watched.len(), 1);
        assert_eq!(as_kim.get_item(&tea, &by(ada.account.id.to_string())).await.map_err(code).unwrap_err(), "WM2003");
        assert_eq!(h.get_item(&tea, &by("9999".into())).await.map_err(code).unwrap_err(), "WM4001");

        // A rating: for its own item alone, in words of a length, and held from then on. Without one Kim, who may have
        // what isn't rated, has it.
        let rate = |system: &str, value: &str| ItemPatch {
            rating: Some(RatingValue { system: system.into(), value: value.into() }),
            ..Default::default()
        };
        let kim_has = async |id: &str| as_kim.get_item(id, &GetItemParams::default()).await.is_ok();
        assert!(kim_has(&tea).await);
        assert_eq!(h.update_item(&film, &rate("age", "3")).await.map_err(code).unwrap_err(), "WM4009");
        for (system, value) in [("", "3"), ("age", " "), ("age", &*"3".repeat(33))] {
            assert_eq!(h.update_item(&tea, &rate(system, value)).await.unwrap_err().status, 400);
        }
        assert!(kim_has(&tea).await && !kim_has(&film).await, "what is refused changes nothing");
        for (system, value, has) in
            [("age", "12", true), ("pegi", "18", false), ("age", "9", true), ("moon", "1", false)]
        {
            h.update_item(&tea, &rate(system, value)).await.unwrap();
            assert_eq!(kim_has(&tea).await, has, "{system} {value}");
            let asked = AllowedRequest { person: kim.id.to_string(), items: vec![tea.clone()] };
            assert_eq!(h.items_allowed(&asked).await.unwrap().allowed, [has], "{system} {value}");
            assert!(h.get_item(&tea, &GetItemParams::default()).await.is_ok(), "the module itself has it");
        }
        // One an administrator chose stays.
        let id: i64 = tea.parse().unwrap();
        db.write(move |tx| {
            let sql = "UPDATE items SET sources = '{\"contentRating\":\"you\"}' WHERE id = ?1";
            tx.execute(sql, [id])?;
            Ok::<_, wms_core::Error>(())
        })
        .await
        .unwrap();
        assert_eq!(h.update_item(&tea, &rate("age", "0")).await.map_err(code).unwrap_err(), "WM4069");
        assert!(!kim_has(&tea).await);

        // The library goes with its module, and the films stay.
        assert_eq!(other.delete_library(&made.id).await.map_err(code).unwrap_err(), "WM4009");
        let renamed = h.rename_library(&made.id, &LibraryRename { name: "Adverts".into() }).await.unwrap();
        assert_eq!(renamed.name, "Adverts");
        let spare = h.create_library(&new("commercials")).await.unwrap();
        h.delete_library(&spare.id).await.unwrap();
        m.remove("shelf", false, &wms_modules::Actor::default()).await.unwrap();
        let left: Vec<_> = core.libraries_for_server().await.unwrap().into_iter().map(|l| l.name).collect();
        assert_eq!(left, ["Films"]);
        m.stop().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_titles_extras_are_told_and_played_only_for_whom_may_see_the_title() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let db = wms_core::Db::open(&data).unwrap();
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let command = [&exe, "--exact", "module_host::tests::child", "--nocapture"].map(Into::into).to_vec();
        let m = Modules::open_with(db.clone(), &data, "0.10.0-alpha", setup(command)).await.unwrap();
        let core = Core::new(db.clone()).await.unwrap();
        let library = wms_library::Library::start(db.clone(), core.clone()).await.unwrap();
        let pictures = data.join("module-pictures");
        let shelves = Arc::new(crate::library_host::Shelves::new(core.clone(), db.clone(), library.clone(), pictures));
        m.set_library(shelves.clone()).unwrap();
        m.set_catalogue(shelves).unwrap();
        m.set_server(server(core.clone(), db.clone(), library.clone(), "127.0.0.1:9797".parse().unwrap(), None, None))
            .unwrap();
        let code = Some(core.setup_code());
        let ada =
            core.create_first_account("Ada", "a long password".into(), "tests".into(), code, home()).await.unwrap();
        let ada = core.viewer(&ada.token).await.unwrap().unwrap();
        core.finish_first_run("0.10.0").await.unwrap();
        let kim = core.create_account(&ada, "Kim", Role::Kids, None, None).await.unwrap();
        let mut limits = core.limits(&ada, kim.id).await.unwrap();
        limits.ages = Some(wms_core::AgeLimit { age: 12, unrated: true });
        limits.time = None; // whatever the hour the test runs
        core.set_limits(&ada, kim.id, limits).await.unwrap();

        // Three titles without a rating of their own but the first: the second is its trailer, the third stays bare.
        let ids = db.write(|tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            let mut ids = Vec::new();
            for (title, age) in [("Lantern", Some(16)), ("Lantern, soon", None), ("Kite", None)] {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, runtime_ms, min_age, added_at, updated_at)
                     VALUES (1, 'movie', ?1, ?1, lower(?1), 90000, ?2, 0, 0)",
                    (title, age),
                )?;
                let id = tx.last_insert_rowid();
                let sql = "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)";
                tx.execute(sql, (id, format!("/media/{title}.mkv")))?;
                ids.push(id);
            }
            Ok::<_, wms_core::Error>(ids)
        });
        let [film, trailer, kite] = ids.await.unwrap()[..] else { panic!("three titles") };
        library.attach(trailer, film, wms_library::Link::Extra, "trailer", "").await.unwrap();

        let asks = ["library.read", "transcode"].map(|a| (a, false));
        let file = package(dir.path(), &manifest("asks", &asks, json!({})), &[]);
        m.install_trusted(&file, &wms_modules::Actor::default()).await.unwrap();
        let all = asks.iter().map(|(c, _)| (*c).into()).collect();
        m.set("asks", true, all, &wms_modules::Actor::default()).await.unwrap();
        let as_kim = Person { id: kim.id.to_string(), name: "Kim".into(), ..Default::default() };
        let itself = m.host_client("asks", None).unwrap();
        let as_kim = m.host_client("asks", Some(as_kim)).unwrap();

        let with_detail = GetItemParams { detail: Some(true), ..Default::default() };
        let extras = itself.get_item(&film.to_string(), &with_detail).await.unwrap().detail.unwrap().extras;
        assert_eq!(extras.len(), 1);
        let one = &extras[0];
        assert_eq!((one.id.clone(), one.runtime, one.min_age), (trailer.to_string(), Some(90.0), Some(16)));
        assert_eq!(one.kind, wms_modules::host_api::ItemExtraKind::Trailer);
        let bare = itself.get_item(&kite.to_string(), &with_detail).await.unwrap();
        assert!(bare.detail.unwrap().extras.is_empty());

        // Kim may see Kite, and neither the film nor its trailer, which has no rating of its own: not to read of, not
        // to play.
        as_kim.get_item(&kite.to_string(), &with_detail).await.unwrap();
        for id in [film, trailer].map(|i| i.to_string()) {
            assert_eq!(as_kim.get_item(&id, &with_detail).await.map_err(|p: Problem| p.code).unwrap_err(), "WM4001");
            let play = TranscodeRequest { item: Some(id), ..Default::default() };
            assert_eq!(as_kim.transcode(&play).await.map_err(|p: Problem| p.code).unwrap_err(), "WM4001");
        }
        let play = TranscodeRequest { item: Some(kite.to_string()), ..Default::default() };
        assert_ne!(as_kim.transcode(&play).await.map_err(|p: Problem| p.code).unwrap_err(), "WM4001");
        m.stop().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_child_kept_from_a_module_is_never_told_it_holds_an_item_and_a_grown_up_is() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let db = wms_core::Db::open(&data).unwrap();
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let command = [&exe, "--exact", "module_host::tests::child", "--nocapture"].map(Into::into).to_vec();
        let m = Modules::open_with(db.clone(), &data, "0.10.0-alpha", setup(command)).await.unwrap();
        let core = Core::new(db.clone()).await.unwrap();
        let library = wms_library::Library::start(db.clone(), core.clone()).await.unwrap();
        listen(&core, &m);
        let pictures = data.join("module-pictures");
        let shelves = Arc::new(crate::library_host::Shelves::new(core.clone(), db.clone(), library.clone(), pictures));
        m.set_library(shelves.clone()).unwrap();
        m.set_catalogue(shelves).unwrap();
        m.set_server(server(core.clone(), db.clone(), library, "127.0.0.1:9797".parse().unwrap(), None, None)).unwrap();
        let code = Some(core.setup_code());
        let ada =
            core.create_first_account("Ada", "a long password".into(), "tests".into(), code, home()).await.unwrap();
        let ada = core.viewer(&ada.token).await.unwrap().unwrap();
        core.finish_first_run("0.10.0").await.unwrap();
        let kim = core.create_account(&ada, "Kim", Role::Kids, None, None).await.unwrap();
        let mut limits = core.limits(&ada, kim.id).await.unwrap();
        limits.ages = Some(wms_core::AgeLimit { age: 12, unrated: true });
        limits.off = [Feature::Games].into();
        core.set_limits(&ada, kim.id, limits).await.unwrap();

        // `fetch` is about games, which are off for Kim, `shelf` isn't, and `asks` is the one that asks.
        let asks = ["library.read", "library.write"].map(|a| (a, false));
        for (id, about) in [("fetch", "games"), ("shelf", "books"), ("asks", "books")] {
            let file = package(dir.path(), &manifest(id, &asks, json!({ "categories": [about] })), &[]);
            m.install_trusted(&file, &wms_modules::Actor::default()).await.unwrap();
            let all = asks.iter().map(|(c, _)| (*c).into()).collect();
            m.set(id, true, all, &wms_modules::Actor::default()).await.unwrap();
        }
        let mut held = Vec::new();
        for id in ["fetch", "shelf"] {
            let h = m.host_client(id, None).unwrap();
            let new = LibraryNew { name: id.into(), kind: "commercials".into(), folder: None };
            let made = h.create_library(&new).await.unwrap().id;
            let entry = LibraryEntry {
                path: format!("{id}://1"),
                kind: "commercial".into(),
                module_kind: Some("clip".into()),
                title: format!("From {id}"),
                fields: [(format!("{id}.shape"), json!("round"))].into(),
                ..Default::default()
            };
            held.push(h.put_library_items(&made, &vec![entry]).await.unwrap().remove(0).id);
        }
        let (fetched, shelved) = (held[0].clone(), held[1].clone());
        // One no module claimed is told as the module's that holds its library.
        let unclaimed = fetched.clone();
        let claim = async |by: Option<&'static str>| {
            let id: i64 = unclaimed.parse().unwrap();
            let set = db.write(move |tx| {
                tx.execute("UPDATE items SET identified_by = ?1 WHERE id = ?2", (by, id))?;
                Ok::<_, wms_core::Error>(())
            });
            set.await.unwrap();
        };

        let acting =
            |id: i64, name: &str, admin| Person { id: id.to_string(), name: name.into(), admin, ..Default::default() };
        let itself = m.host_client("asks", None).unwrap();
        let as_ada = m.host_client("asks", Some(acting(ada.account.id, "Ada", true))).unwrap();
        let as_kim = m.host_client("asks", Some(acting(kim.id, "Kim", false))).unwrap();
        type Told = (String, Option<String>, Option<String>);
        let told = |i: wms_modules::host_api::Item| -> Told { (i.id, i.module, i.module_kind) };
        let both = |id: &String, by: &str| -> Told { (id.clone(), Some(by.into()), Some("clip".into())) };
        let of = |module: &str| ListItemsParams { module: Some(module.into()), ..Default::default() };
        let clips = || ListItemsParams { module_kind: Some("clip".into()), ..Default::default() };
        let count = |module: Option<&str>, kind: Option<&str>, by: &str| ListFacetsParams {
            by: by.into(),
            module: module.map(Into::into),
            module_kind: kind.map(Into::into),
            ..Default::default()
        };

        for (who, h) in [("the module itself", &itself), ("a grown-up", &as_ada)] {
            let one = h.get_item(&fetched, &GetItemParams::default()).await.unwrap();
            assert_eq!(told(one), both(&fetched, "fetch"), "{who}");
            let all: Vec<_> =
                h.list_items(&ListItemsParams::default()).await.unwrap().items.into_iter().map(told).collect();
            assert_eq!(all, [both(&fetched, "fetch"), both(&shelved, "shelf")], "{who}");
            assert_eq!(h.list_items(&of("fetch")).await.unwrap().items.len(), 1, "{who}");
            assert_eq!(h.list_items(&clips()).await.unwrap().items.len(), 2, "{who}");
            assert_eq!(h.list_facets(&count(Some("fetch"), None, "library")).await.unwrap().count, 1, "{who}");
            let shapes = h.list_facets(&count(None, Some("clip"), "fetch.shape")).await.unwrap();
            assert_eq!((shapes.count, shapes.facets[0].values.len()), (2, 1), "{who}");
        }

        // Its player and its fields name it too, and so may the kind it gave.
        let route = PlayRoute { route: format!("/play/clips/fetch/{fetched}") };
        m.host_client("fetch", None).unwrap().set_play_route(&fetched, &route).await.unwrap();
        let named = |i: wms_modules::host_api::Item| (i.kind, i.play_route.is_some(), i.fields.len());
        let one = as_ada.get_item(&fetched, &GetItemParams::default()).await.unwrap();
        assert_eq!(named(one), ("commercial".into(), true, 1));
        let one = as_kim.get_item(&fetched, &GetItemParams::default()).await.unwrap();
        assert_eq!(named(one), ("video".into(), false, 0));
        let all = as_kim.list_items(&ListItemsParams::default()).await.unwrap().items;
        let all: Vec<_> = all.into_iter().map(named).collect();
        assert_eq!(all, [("video".into(), false, 0), ("commercial".into(), false, 1)]);
        let theirs = ListItemsParams { kind: Some("commercial".into()), ..Default::default() };
        assert_eq!(as_kim.list_items(&theirs).await.unwrap().items.len(), 1, "a kind finds what it is told of alone");
        assert_eq!(as_ada.list_items(&theirs).await.unwrap().items.len(), 2);
        let kinds = as_kim.list_facets(&count(None, None, "kind")).await.unwrap();
        let kinds: Vec<_> = kinds.facets[0].values.iter().map(|v| (v.value.as_str(), v.count)).collect();
        assert_eq!(kinds, [("commercial", 1), ("video", 1)]);

        for by in [Some("fetch"), None] {
            claim(by).await;
            // The item itself stays there for Kim: only whose it is isn't told.
            let one = as_kim.get_item(&fetched, &GetItemParams::default()).await.unwrap();
            assert_eq!(told(one), (fetched.clone(), None, None), "claimed by {by:?}");
            let all = as_kim.list_items(&ListItemsParams::default()).await.unwrap().items;
            let all: Vec<_> = all.into_iter().map(told).collect();
            assert_eq!(all, [(fetched.clone(), None, None), both(&shelved, "shelf")], "claimed by {by:?}");
            let named = ListItemsParams { ids: Some(fetched.clone()), ..Default::default() };
            let named = as_kim.list_items(&named).await.unwrap().items.remove(0);
            assert_eq!(told(named), (fetched.clone(), None, None), "claimed by {by:?}");

            // Asking by the module answers as for one that isn't there at all.
            for module in ["fetch", "nothing"] {
                let page = as_kim.list_items(&of(module)).await.unwrap();
                assert!(page.items.is_empty() && page.next.is_none(), "{module}, claimed by {by:?}");
                let counted = as_kim.list_facets(&count(Some(module), None, "library")).await.unwrap();
                assert!(counted.count == 0 && counted.facets[0].values.is_empty(), "{module}, claimed by {by:?}");
            }
            let found: Vec<_> = as_kim.list_items(&clips()).await.unwrap().items.into_iter().map(|i| i.id).collect();
            assert_eq!(found, std::slice::from_ref(&shelved), "claimed by {by:?}");
            let counted = as_kim.list_facets(&count(None, Some("clip"), "fetch.shape,shelf.shape")).await.unwrap();
            let values: Vec<_> = counted.facets.iter().map(|f| f.values.len()).collect();
            assert_eq!((counted.count, values), (1, vec![0, 1]), "claimed by {by:?}");
        }

        // A module that is off is one nobody can tell about: left out for Kim, and still told to a grown-up.
        claim(Some("fetch")).await;
        m.set("shelf", false, vec![], &wms_modules::Actor::default()).await.unwrap();
        let one = as_kim.get_item(&shelved, &GetItemParams::default()).await.unwrap();
        assert_eq!(told(one), (shelved.clone(), None, None));
        assert!(as_kim.list_items(&of("shelf")).await.unwrap().items.is_empty());
        let one = as_ada.get_item(&shelved, &GetItemParams::default()).await.unwrap();
        assert_eq!(told(one), both(&shelved, "shelf"));
        m.stop().await;
    }
}
