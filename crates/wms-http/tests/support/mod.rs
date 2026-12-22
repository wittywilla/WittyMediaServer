// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A real server on a free port, and what's needed to talk to it.

#![allow(dead_code, clippy::unwrap_used)]

use std::{net::SocketAddr, sync::Arc};

use bytes::Bytes;
use http::{Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper_util::{
    client::legacy::{Client as Http, connect::HttpConnector},
    rt::TokioExecutor,
};
use serde_json::Value;
use tempfile::TempDir;
use witty_client_api::{Client, Secret, Transport, types::*};
use wms_core::{Core, Db};
use wms_http::App;

/// A password that's fine, and easy to look for where it shouldn't be.
pub const PASSWORD: &str = "correct-horse-battery";

pub struct Server {
    pub address: SocketAddr,
    pub core: Core,
    /// The areas' services, when this server has them.
    pub notify: Option<wms_notify::Service>,
    pub remote: Option<wms_remote::service::Service>,
    /// Private connections, when the server was started with them.
    pub p2p: Option<wms_p2p::Service>,
    /// What the service's helper was told, when it was.
    pub helper: Option<wms_p2p::FakeHelper>,
    pub network: wms_http::Network,
    /// The server's data folder.
    pub data: std::path::PathBuf,
    /// The server's database.
    pub db: Db,
    /// Its doctor, so that a test can hold the one turn there is.
    pub repair: wms_diag::doctor::Service,
    _folder: TempDir,
}

#[derive(Debug, Clone)]
pub struct Wire {
    address: SocketAddr,
    http: Http<HttpConnector, Full<Bytes>>,
    extra: Vec<(&'static str, &'static str)>,
}

impl Transport for Wire {
    type Error = std::io::Error;

    async fn send(&self, request: Request<Bytes>) -> Result<Response<Bytes>, std::io::Error> {
        let (parts, body) = self.open(request).await?.into_parts();
        Ok(Response::from_parts(parts, body.collect().await.map_err(std::io::Error::other)?.to_bytes()))
    }
}

impl Wire {
    /// Sends a request, and leaves the answer's body to be read.
    pub async fn open(&self, request: Request<Bytes>) -> Result<Response<Incoming>, std::io::Error> {
        let (mut parts, body) = request.into_parts();
        parts.uri = format!("http://{}{}", self.address, parts.uri).parse().map_err(std::io::Error::other)?;
        for (name, value) in &self.extra {
            parts.headers.insert(*name, value.parse().unwrap());
        }
        self.http.request(Request::from_parts(parts, Full::new(body))).await.map_err(std::io::Error::other)
    }
}

/// One device's live events.
pub struct Listening {
    body: Incoming,
    text: String,
}

impl Listening {
    /// The next event and its id, or `None` once the stream is over.
    pub async fn next(&mut self) -> Option<(String, ServerEvent)> {
        loop {
            if let Some((message, rest)) = self.text.split_once("\n\n") {
                let (message, rest) = (message.to_owned(), rest.to_owned());
                self.text = rest;
                // A line that only shows the connection works.
                if message.starts_with(':') {
                    continue;
                }
                let (id, data) = message.strip_prefix("id: ").unwrap().split_once("\ndata: ").unwrap();
                return Some((id.to_owned(), serde_json::from_str(data).unwrap()));
            }
            let frame = tokio::time::timeout(std::time::Duration::from_secs(10), self.body.frame()).await;
            let frame = frame.expect("no event came").and_then(Result::ok)?;
            self.text.push_str(std::str::from_utf8(frame.data_ref().unwrap()).unwrap());
        }
    }

    /// What the next event is about.
    pub async fn kind(&mut self) -> Option<EventKind> {
        self.next().await.map(|(_, event)| event.kind)
    }
}

/// What a proxy that encrypts adds to a request from the internet.
pub const AWAY: [(&str, &str); 2] = [("x-forwarded-for", "192.0.2.1"), ("x-forwarded-proto", "https")];

impl Server {
    /// Sets one of the server's shared settings, as the settings area does.
    pub async fn set_setting(&self, key: &'static str, value: &'static str) {
        self.db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
                    [key, value],
                )
                .map(|_| ())
                .map_err(wms_db::Error::from)
            })
            .await
            .unwrap();
    }

    pub async fn start() -> Server {
        Server::start_with(false).await
    }

    /// With `setup_from_home` as the config file can set it.
    pub async fn start_with(setup_from_home: bool) -> Server {
        Server::start_app(true, setup_from_home, None, false, true, None, |app| app).await
    }

    /// With an updater, so the update operations work.
    pub async fn start_updating(updater: wms_update::Updater) -> Server {
        Server::start_app(true, false, Some(updater), false, true, None, |app| app).await
    }

    /// With the logs, system facts and statistics. Every server of one test program shares one log, since a
    /// program has only one place for it.
    pub async fn start_diag() -> Server {
        Server::start_app(true, false, None, true, true, None, |app| app).await
    }

    /// As [`Server::start_diag`], with the app built further by `build`.
    pub async fn start_diag_built(build: impl FnOnce(App) -> App) -> Server {
        Server::start_app(true, false, None, true, true, None, build).await
    }

    /// Without the areas' services (notifications, remote access): what they answer is 503.
    pub async fn start_bare() -> Server {
        Server::start_app(true, false, None, false, false, None, |app| app).await
    }

    /// With private connections, as every server has them; `helper` says what their helper was told.
    pub async fn start_p2p() -> Server {
        Server::start_app(true, false, None, false, true, None, |app| app).await
    }

    /// With the app built further by `build`, such as an area's own service put in the place of the one it has.
    pub async fn start_built(build: impl FnOnce(App) -> App) -> Server {
        Server::start_app(true, false, None, false, true, None, build).await
    }

    /// With WittyDiagnoser, and these modules to check discs. Its folders are in the server's data folder, and a
    /// storage check keeps to small limits.
    pub async fn start_diagnoser(checkers: std::sync::Arc<dyn wms_diag::diagnoser::DiscCheckers>) -> Server {
        Server::start_app(true, false, None, false, true, Some(checkers), |app| app).await
    }

    /// With the administrator's screens, over the areas this server has: `with_diag` adds the logs and system facts,
    /// `areas` the notifications, remote access and private connections. The app comes back too, as the screens read
    /// the server's areas through it.
    pub async fn start_admin(with_diag: bool, areas: bool) -> (Server, App) {
        Server::start_admin_and(with_diag, areas, Vec::new()).await
    }

    /// As [`Server::start_admin`], with `more` pages beside the server's own.
    pub async fn start_admin_and(
        with_diag: bool,
        areas: bool,
        more: Vec<std::sync::Arc<dyn wms_screens::Pages>>,
    ) -> (Server, App) {
        let kept = std::sync::Arc::new(std::sync::Mutex::new(None));
        let keep = kept.clone();
        let server = Server::start_app(false, false, None, with_diag, areas, None, move |app| {
            *keep.lock().unwrap() = Some(app.clone());
            app.server_screens_and(more)
        })
        .await;
        let app = kept.lock().unwrap().take().unwrap();
        (server, app)
    }

    /// Looking for FFmpeg there.
    pub async fn start_media(locate: wms_media::Locate) -> Server {
        Server::start_built(move |app| app.ffmpeg(locate)).await
    }

    /// Asking metadata providers through `fetch`, at these addresses.
    pub async fn start_metadata(fetch: Arc<dyn wms_metadata::Fetch>, urls: wms_metadata::Urls) -> Server {
        Server::start_built(move |app| app.metadata(fetch, urls)).await
    }

    /// With remote access as a new server has it: off.
    pub async fn start_closed() -> Server {
        Server::start_app(false, false, None, false, true, None, |app| app).await
    }

    async fn start_app(
        from_away: bool,
        setup_from_home: bool,
        updater: Option<wms_update::Updater>,
        with_diag: bool,
        areas: bool,
        checkers: Option<std::sync::Arc<dyn wms_diag::diagnoser::DiscCheckers>>,
        build: impl FnOnce(App) -> App,
    ) -> Server {
        let folder = tempfile::tempdir().unwrap();
        let db = Db::open(folder.path()).unwrap();
        let modules = wms_modules::Modules::open(db.clone(), folder.path(), "0.10.0-alpha").await.unwrap();
        let after = wms_modules::AfterUpdate::look(modules.clone()).await.unwrap();
        let core = Core::new(db.clone()).await.unwrap();
        let listener = wms_http::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = listener.local_addr().unwrap();
        let network = wms_http::Network::new(address, wms_config::SetBy::File, folder.path().join("config.toml"));
        // Uploads leave a megabyte free, so that a test drive is never "full".
        let rules = wms_backup::Rules { protect: Vec::new(), free_floor: 1 << 20 };
        let folders = wms_backup::Folders::new(folder.path());
        let backups = wms_backup::Service::open(db.clone(), folders, "test", rules).await.unwrap();
        let mut settings = wms_diag::doctor::Settings::new(folder.path(), "0.10.0-alpha");
        settings.areas = vec![wms_db::core_area(), wms_modules::area()];
        let repair = wms_diag::doctor::Service::new(settings);
        let reset = wms_backup::reset::Folders { data: folder.path().to_path_buf(), ..Default::default() };
        let mut app = App::new(core.clone(), "test".into(), network.clone())
            .repair(repair.clone())
            .reset(reset)
            .setup_from_home(setup_from_home)
            .backup(backups)
            .modules(modules)
            .after_update(after);
        // A test never asks the internet: unless it brings its own stand-in, every provider answers "not found".
        app = app.metadata(Arc::new(wms_metadata::FixtureFetch::new()), wms_metadata::Urls::default());
        if let Some(updater) = updater {
            app = app.updater(updater);
        }
        if with_diag {
            app = app.diag(diag(&folder, db.clone()).await);
        }
        if let Some(checkers) = checkers {
            app = app.diagnoser(diagnoser(&folder, checkers));
        }
        let (mut notify, mut remote, mut p2p, mut helper) = (None, None, None, None);
        if areas {
            db.steps(wms_notify::AREA, wms_notify::STEPS).await.unwrap();
            let service = wms_notify::Service::new(db.clone());
            app = app.notify(service.clone());
            notify = Some(service);
            let service = wms_remote::service::Service::new(
                db.clone(),
                folder.path(),
                address,
                wms_remote::settings::RemoteConfig {
                    remote_access: from_away.then_some(true),
                    ..wms_remote::settings::RemoteConfig::default()
                },
            );
            service.start().await.unwrap();
            // Nothing in a test asks the network for a router.
            let none: wms_remote::service::Finder = std::sync::Arc::new(|| {
                Box::pin(async {
                    wms_remote::portmap::Probe { error: "no router in a test".into(), ..Default::default() }
                })
            });
            service.set_router_finder(none);
            app = app.remote(service.clone());
            remote = Some(service);
            let together = wms_together::Service::new(wms_together::Fixed::default(), wms_together::NoItems);
            together.start();
            app = app.together(together);
            let fake = wms_p2p::FakeHelper::new();
            let service = wms_p2p::Service::start(db.clone(), std::sync::Arc::new(fake.clone())).await.unwrap();
            app = app.p2p(service.clone());
            p2p = Some(service);
            helper = Some(fake);
        }
        let app = build(app);
        let limits = app.connections();
        tokio::spawn(wms_http::serve(listener, app.router(), limits, std::future::pending()));
        Server {
            address,
            core,
            notify,
            remote,
            p2p,
            helper,
            network,
            data: folder.path().to_path_buf(),
            db,
            repair,
            _folder: folder,
        }
    }

    pub fn wire(&self) -> Wire {
        Wire { address: self.address, http: Http::builder(TokioExecutor::new()).build_http(), extra: Vec::new() }
    }

    /// A client that isn't signed in.
    pub fn client(&self) -> Client<Wire> {
        Client::new(self.wire())
    }

    /// The same, from the internet through a proxy that encrypts: a request that was passed on is never from the
    /// server's own computer. The server has to let in who is away, as [`Server::start`] does.
    pub fn away(&self) -> Client<Wire> {
        Client::new(Wire { extra: AWAY.to_vec(), ..self.wire() })
    }

    /// From another device on the home network: not the server's own computer.
    pub fn home(&self) -> Client<Wire> {
        Client::new(Wire { extra: vec![("host", "media-box.lan")], ..self.wire() })
    }

    /// A client that isn't signed in, whose requests also say this.
    pub fn saying(&self, extra: &[(&'static str, &'static str)]) -> Client<Wire> {
        Client::new(Wire { extra: extra.to_vec(), ..self.wire() })
    }

    /// From the internet with nothing hiding it: a name the internet can find, no proxy and no encryption.
    pub fn elsewhere(&self) -> Client<Wire> {
        Client::new(Wire { extra: vec![("host", "media.example.com")], ..self.wire() })
    }

    /// Makes the first account, `owner`, and a client signed in as it.
    pub async fn owner(&self) -> Client<Wire> {
        let first = FirstAccount {
            name: "owner".into(),
            password: PASSWORD.into_secret(),
            device: "test".into(),
            setup_code: None,
        };
        let made = self.client().create_first_account(&first).await.unwrap();
        self.client().with_token(made.token)
    }

    pub async fn sign_in(&self, name: &str) -> Client<Wire> {
        self.client().with_token(self.token(name).await)
    }

    /// Signs in, and gives the token itself.
    pub async fn token(&self, name: &str) -> Secret {
        let credentials = Credentials {
            name: name.into(),
            password: Some(PASSWORD.into_secret()),
            code: None,
            device: "test".into(),
        };
        self.client().create_session(&credentials).await.unwrap().token
    }

    /// One request, without the typed client.
    pub async fn raw(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<(&str, &str)>,
    ) -> (StatusCode, http::HeaderMap, String) {
        let mut request = Request::builder().method(method).uri(path);
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        if let Some((kind, _)) = body {
            request = request.header(header::CONTENT_TYPE, kind);
        }
        let body = Bytes::from(body.map(|(_, text)| text.to_owned()).unwrap_or_default());
        let (parts, body) = self.wire().open(request.body(body).unwrap()).await.unwrap().into_parts();
        let endless = parts.headers.get(header::CONTENT_TYPE).is_some_and(|kind| kind == "text/event-stream");
        let body = if endless { Bytes::new() } else { body.collect().await.unwrap().to_bytes() };
        (parts.status, parts.headers, String::from_utf8(body.to_vec()).unwrap())
    }

    /// One request with these headers and a JSON body.
    pub async fn json(
        &self,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (StatusCode, http::HeaderMap, String) {
        let request = Request::builder().method("POST").uri(path).header(header::CONTENT_TYPE, "application/json");
        let request = headers.iter().fold(request, |request, (name, value)| request.header(*name, *value));
        let (parts, body) =
            self.wire().open(request.body(Bytes::from(body.to_owned())).unwrap()).await.unwrap().into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        (parts.status, parts.headers, String::from_utf8(body.to_vec()).unwrap())
    }

    /// One request with a body of bytes, and what came back as bytes.
    pub async fn bytes(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        headers: &[(&str, &str)],
        body: Bytes,
    ) -> (StatusCode, http::HeaderMap, Bytes) {
        let request = Request::builder().method(method).uri(path);
        let request = headers.iter().fold(request, |request, (name, value)| request.header(*name, *value));
        let request = match token {
            Some(token) => request.header(header::AUTHORIZATION, format!("Bearer {token}")),
            None => request,
        };
        let (parts, body) = self.wire().open(request.body(body).unwrap()).await.unwrap().into_parts();
        (parts.status, parts.headers, body.collect().await.unwrap().to_bytes())
    }

    /// One request with these headers and no body, as a browser might send it.
    pub async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
    ) -> (StatusCode, http::HeaderMap, String) {
        let request = Request::builder().method(method).uri(path);
        let request = headers.iter().fold(request, |request, (name, value)| request.header(*name, *value));
        let (parts, body) = self.wire().open(request.body(Bytes::new()).unwrap()).await.unwrap().into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        (parts.status, parts.headers, String::from_utf8(body.to_vec()).unwrap())
    }

    /// One request with these headers and a JSON body.
    pub async fn send_json(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (StatusCode, http::HeaderMap, String) {
        let request = Request::builder().method(method).uri(path).header(header::CONTENT_TYPE, "application/json");
        let request = headers.iter().fold(request, |request, (name, value)| request.header(*name, *value));
        let (parts, body) =
            self.wire().open(request.body(Bytes::from(body.to_owned())).unwrap()).await.unwrap().into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        (parts.status, parts.headers, String::from_utf8(body.to_vec()).unwrap())
    }

    /// Listens to the live events.
    pub async fn listen(&self, token: &Secret, last: Option<&str>) -> Listening {
        let token = format!("Bearer {}", token.expose());
        let mut request = Request::get("/api/v2/events").header(header::AUTHORIZATION, token);
        if let Some(last) = last {
            request = request.header("last-event-id", last);
        }
        // A browser would take it compressed, and then nothing could be read until a block is full.
        let request = request.header(header::ACCEPT_ENCODING, "gzip").body(Bytes::new()).unwrap();
        let answer = self.wire().open(request).await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        assert_eq!(answer.headers().get(header::CONTENT_ENCODING), None);
        Listening { body: answer.into_body(), text: String::new() }
    }
}

pub trait IntoSecret {
    fn into_secret(self) -> witty_client_api::Secret;
}

impl IntoSecret for &str {
    fn into_secret(self) -> witty_client_api::Secret {
        witty_client_api::Secret::new(self)
    }
}

/// The contract, with every object closed: an answer with a field nobody wrote down fails.
pub fn contract() -> Value {
    let mut contract: Value = serde_json::from_str(wms_api::CONTRACT).unwrap();
    for schema in contract["components"]["schemas"].as_object_mut().unwrap().values_mut() {
        if schema["type"] == "object" {
            schema["additionalProperties"] = false.into();
        }
    }
    contract
}

/// The one log of this test program, kept for as long as it runs.
pub struct Logging {
    pub logger: wms_log::Logger,
    pub dir: std::path::PathBuf,
    _log: wms_log::Log,
    _dir: TempDir,
}

pub fn logging() -> &'static Logging {
    use tracing_subscriber::layer::SubscriberExt;
    static LOGGING: std::sync::OnceLock<Logging> = std::sync::OnceLock::new();
    LOGGING.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let (log, layer) = wms_log::build(dir.path(), "info", false).unwrap();
        let logger = log.logger();
        tracing::subscriber::set_global_default(tracing_subscriber::registry().with(layer)).unwrap();
        Logging { logger, dir: dir.path().to_path_buf(), _log: log, _dir: dir }
    })
}

/// Every server of one test program shares one logger, and each diag service sets its levels as it starts. A test
/// that changes the levels and reads them back holds this for writing, so no server starts in the middle of it.
pub static LOG_LEVELS: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

fn diagnoser(
    folder: &TempDir,
    checkers: std::sync::Arc<dyn wms_diag::diagnoser::DiscCheckers>,
) -> wms_diag::diagnoser::Diagnoser {
    use std::time::Duration;
    let own = |name: &str| {
        let path = folder.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    };
    let folders = wms_diag::diagnoser::ServerFolders {
        data: folder.path().to_path_buf(),
        transcode: own("transcode"),
        cache: own("cache"),
        images: own("images"),
        logs: own("logs"),
    };
    wms_diag::diagnoser::Diagnoser::new(wms_diag::diagnoser::Setup {
        folders,
        version: "test".into(),
        busy: None,
        storage: wms_diag::storage::StorageContext::default(),
        checkers,
        limits: wms_diag::storage::Limits {
            walk_entries: 50,
            walk_budget: Duration::from_secs(5),
            speed_bytes: 1 << 20,
            speed_budget: Duration::from_secs(5),
            write_bytes: 1 << 20,
        },
    })
}

async fn diag(folder: &TempDir, db: wms_db::Db) -> wms_diag::service::Diag {
    let _starting = LOG_LEVELS.read().await;
    let log = logging();
    let setup = wms_diag::service::Setup {
        logger: log.logger.clone(),
        db,
        data_dir: folder.path().to_path_buf(),
        log_dir: log.dir.clone(),
        crash_dir: folder.path().join("crash"),
        folders: Vec::new(),
        ffmpeg: None,
        probe_hardware: false,
        roomy: false,
    };
    wms_diag::service::Diag::start(setup).await.unwrap()
}
